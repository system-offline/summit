import AppKit
import Metal
import PerformEngine
import QuartzCore
import SummitUI
import SwiftUI

/// Zoom of the scrolling waveforms (seconds across the lane), shared by both decks so beats line up. 2–256 s
/// ([waveread] was 128: a saved zoom from before is inside the new range and loads as it is).
@MainActor
enum PerformWaveZoom {
    nonisolated static let range = 2.0...256.0
    /// A saved zoom as it loads: itself inside the range, else the default 8 s.
    nonisolated static func loaded(_ saved: Double?) -> Double { saved.map { range.contains($0) ? $0 : 8 } ?? 8 }
    static var seconds: Double = {
        // Snapshots: SUMMIT_SNAPSHOT_WAVE=zoom=64 (in memory only).
        if PerformModel.isSnapshot, let z = PerformWaveLook.snapshotFlags.compactMap({ $0.hasPrefix("zoom=") ? Double($0.dropFirst(5)) : nil }).first { return min(max(z, range.lowerBound), range.upperBound) }
        return loaded(FastPrefs.read("perform.zoom") as Double?)
    }() {
        didSet {
            guard seconds != oldValue else { return }
            PerformModel.shared.wake()   // [uifix]
            // [swcpu] Every scroll step wrote `UserDefaults.standard`, which re-evaluates every @AppStorage view in the
            // app: FastPrefs, once the zooming pauses.
            save?.invalidate()
            save = Timer.scheduledTimer(withTimeInterval: 0.4, repeats: false) { _ in // ADR-0004
                MainActor.assumeIsolated { if !PerformModel.isSnapshot { FastPrefs.store.set(seconds, forKey: "perform.zoom") } }
            }
        }
    }
    /// A lane shows `seconds` of real time: what of its track plays in them at the deck's tempo. (Every lane showed as many
    /// seconds of its own track: two synced decks met at the playhead and drifted apart away from it.)
    static func seconds(atRate rate: Double) -> Double { seconds * (rate > 0.05 ? rate : 1) }
    private static var save: Timer?
    static func zoom(by factor: Double) { seconds = min(max(seconds * factor, range.lowerBound), range.upperBound) }
    /// Two fingers over a lane, or over what lies on it (its letter, the zoom buttons).
    static func scroll(_ e: NSEvent) {
        let dy = e.hasPreciseScrollingDeltas ? e.scrollingDeltaY / 12 : e.scrollingDeltaY
        if dy != 0 { zoom(by: pow(1.15, -Double(dy))) }
    }
    static func pinch(_ e: NSEvent) { zoom(by: 1 / max(1 + Double(e.magnification), 0.2)) }
}

/// One deck's waveform: `.zoom` (scrolling, playhead centred, beat grid) or `.overview` (whole track). Click jumps (on the
/// beat while playing), drag scrubs, scroll zooms.
/// [swcpu] It draws nothing with Metal per frame itself. The zoomed lanes are all drawn into one Metal layer by
/// `PerformWaveLanesView` (one drawable, one command buffer and one present a frame, whatever the number of decks); this
/// view says what its lane shows and takes the mouse. An overview is two still pictures (unplayed and played colours),
/// made again only when the track, a cue or the loop changes; the playhead is a layer moved over them.
@MainActor
final class PerformWaveView: NSView, PerformFrameSink {
    enum Kind { case zoom, overview }
    let kind: Kind
    let deck: Int
    weak var model: PerformModel?

    private let renderer = PerformWaveRenderer.shared
    nonisolated static let maxRects = 800   // [waveread] 640 before the bar numbers (five rectangles a phrase line)
    /// Snapshot mode: pictures are made right away, on the main thread, in sRGB.
    private let offscreen = PerformModel.isSnapshot

    // Overview layers: the unplayed picture, the played one clipped at the playhead, slip shadow, playhead, hover line.
    private var still: OverviewLayers?
    private var stillSig: [Double] = []
    private var stillGen = 0
    nonisolated private let stillQueue = DispatchQueue(label: "perform.overview", qos: .userInitiated)
    /// Overview pictures made (tests: a playing deck makes none).
    private(set) var stillsMade = 0

    init(kind: Kind, deck: Int) {
        self.kind = kind
        self.deck = deck
        super.init(frame: .zero)
        wantsLayer = true
        if kind == .overview {
            let o = OverviewLayers(deck: deck)
            still = o
            layer?.addSublayer(o.root)
            layer?.backgroundColor = NSColor(Color(hex: PerformColors.bg)).cgColor
        }
        layerContentsRedrawPolicy = .never
    }

    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { kind == .overview }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard kind == .overview else { return }   // the lanes view is the zoomed lanes' sink
        if window != nil { model?.addSink(self); refreshNow() } else { model?.removeSink(self) }
    }

    private var lastBackingKey = ""
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let key = "\(window?.backingScaleFactor ?? 0)|\(window?.colorSpace?.localizedName ?? "")"
        guard key != lastBackingKey else { return }
        lastBackingKey = key
        if kind == .overview { refreshNow() }
    }

    override func setFrameSize(_ s: NSSize) {
        let old = frame.size
        super.setFrameSize(s)
        if kind == .overview, s != old { refreshNow() }
    }

    private func refreshNow() { stillSig = []; still?.phPx = .min; model.map(render) }

    private var scale: CGFloat { window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2 }

    // MARK: per frame (overview)

    func render(_ m: PerformModel) {
        guard kind == .overview, let r = renderer, let still, bounds.width > 1, bounds.height > 1 else { return }
        let sig = stillSignature(m)
        if sig != stillSig {
            if !offscreen, m.waveforms[deck] != nil, r.binsBuffer(deck: deck, gen: m.waveGen[deck], waveform: m.waveforms[deck]) == nil {
                // Wait for maxTable build before rendering overview stills (avoids blank double-render).
            } else {
                stillSig = sig
                stillGen += 1
                makeStills(r, m, still, gen: stillGen)
            }
        }
        let d = m.decks[deck]
        let px = Double(bounds.width * scale), per = px / max(d.duration, 0.001)
        let slip = d.loaded ? d.slipPosition.flatMap { abs($0 - m.playhead[deck]) > 0.02 ? $0 * per : nil } : nil
        still.turn = d.playing ? 3 + deck % 3 : 0
        still.move(playhead: d.status == .empty ? nil : m.playhead[deck] * per, slip: slip, hover: hover ? hoverX : nil, size: bounds.size, scale: scale)
    }

    /// Everything the two still pictures show.
    private func stillSignature(_ m: PerformModel) -> [Double] {
        let vr = VocalRegionStore.shared
        if deck < PerformStemsModel.decks { vr.checkUpgrade(uid: m.trackIDs[deck], stemsReady: PerformStemsModel.shared.deck[deck].ready) }
        let d = m.decks[deck]
        var s: [Double] = [Double(bounds.width * scale), Double(bounds.height * scale), Double(m.waveGen[deck]), d.duration, d.cuePoint,
                           Double(d.status.rawValue), m.waveforms[deck] == nil ? 0 : 1, Double(vr.gen), Double(PerformWaveRenderer.tablesReady),
                           Double(PerformWaveLook.gen)]
        for i in 0..<8 { s.append(d.hotcues[i] ?? -1) }
        if let l = m.frame?.deck(deck).loop { s.append(l.start); s.append(l.end) }
        return s
    }

    private func makeStills(_ r: PerformWaveRenderer, _ m: PerformModel, _ still: OverviewLayers, gen: Int) {
        stillsMade += 1
        var inp = input(m)
        inp.hover = false
        let size = CGSize(width: (bounds.width * scale).rounded(), height: (bounds.height * scale).rounded())
        // The pictures carry the display's own colour space, so their colours reach the glass unconverted, as the Metal
        // lanes' do.
        let space = offscreen ? CGColorSpace(name: CGColorSpace.sRGB)! : (window?.screen ?? NSScreen.main)?.colorSpace?.cgColorSpace ?? CGColorSpace(name: CGColorSpace.sRGB)!
        still.setColors(space)
        if offscreen {
            still.set(Self.picture(r, inp, .unplayed, size, space), Self.picture(r, inp, .played, size, space))
            return
        }
        nonisolated(unsafe) let s = space
        stillQueue.async { [weak self] in
            nonisolated(unsafe) let a = Self.picture(r, inp, .unplayed, size, s), b = Self.picture(r, inp, .played, size, s)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self, self.stillGen == gen else { return }   // a newer one is on its way
                    self.still?.set(a, b)
                }
            }
        }
    }

    /// One waveform drawn into a picture (an overview's stills, tests).
    nonisolated static func picture(_ r: PerformWaveRenderer, _ inp: WaveInput, _ part: WaveInput.Part, _ size: CGSize, _ space: CGColorSpace) -> CGImage? {
        var inp = inp
        inp.part = part
        let w = Int(size.width), h = Int(size.height)
        guard w > 0, h > 0, let bytes = pixels(r, [WaveLane(input: inp, y: 0, height: Float(h))], width: w, height: h),
              let provider = CGDataProvider(data: bytes as CFData) else { return nil }
        let info = CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        return CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4, space: space, bitmapInfo: info,
                       provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }

    /// Lanes drawn offscreen: BGRA bytes.
    nonisolated static func pixels(_ r: PerformWaveRenderer, _ lanes: [WaveLane], width w: Int, height h: Int) -> Data? {
        let td = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: PerformWaveRenderer.pixelFormat, width: w, height: h, mipmapped: false)
        td.usage = [.renderTarget, .shaderRead]
        td.storageMode = .shared
        guard let st = WaveRenderState(r.device, lanes: lanes.count, buffers: 1), let tex = r.device.makeTexture(descriptor: td),
              let cb = r.queue.makeCommandBuffer() else { return nil }
        encode(r, lanes, st, cb: cb, target: tex, size: CGSize(width: w, height: h))
        cb.commit()
        cb.waitUntilCompleted()
        var bytes = Data(count: w * h * 4)
        bytes.withUnsafeMutableBytes { tex.getBytes($0.baseAddress!, bytesPerRow: w * 4, from: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0) }
        return bytes
    }

    // MARK: what a lane shows

    func input(_ m: PerformModel) -> WaveInput {
        let f = m.frame?.deck(deck)
        let ui = m.decks[deck], span = PerformWaveZoom.seconds(atRate: m.laneRate(deck))
        let hide = kind == .zoom && PracticeMode.shared.enabled
        var inp = WaveInput(kind: kind, deck: deck, d: ui, ph: m.playhead[deck], zoom: span,
                         beatOffset: f?.beatOffset ?? 0, loop: f?.loop.map { ($0.start, $0.end) },
                         gen: m.waveGen[deck], wave: hide ? nil : m.waveforms[deck], hover: hover, hoverX: hoverX, scale: scale)
        inp.offscreen = offscreen
        inp.hideWaveform = hide
        inp.colours = PerformWaveLook.colours
        if kind == .zoom { inp.bright = brightTarget(m) }   // [waveread] the lanes view fades towards it
        if !hide {
            inp.vocals = VocalRegionStore.shared.bands(uid: m.trackIDs[deck])   // [vocals] nil while toggled off
            // [sync] Dynamic grids: the real beats (and grey lines where the grid is unsure).
            if kind == .zoom, ui.gridDynamic, let e = m.engineForGrid {
                e.gridBeats(deck: deck, from: m.playhead[deck] - span, to: m.playhead[deck] + span, into: &beatBuf)
                inp.beats = beatBuf
            }
            if kind == .zoom { inp.accents = PerformAccentStore.shared.ticks(uid: m.trackIDs[deck]) }   // [accents] nil unless toggled on
        }
        return inp
    }

    /// [waveread] How bright this deck's lane is drawn: full, or dimmed while another deck is the one that's heard.
    func brightTarget(_ m: PerformModel, live: Int? = nil) -> Float {
        guard PerformWaveLook.dimIdle else { return 1 }
        return PerformWaveLook.brightness(dimIdle: true, live: live ?? PerformWaveLook.liveMask(m), deck: deck)
    }

    /// What a zoomed lane's picture depends on besides the playhead: equal → the last `input` still holds (its beats
    /// reach a whole lane's width to each side).
    struct LaneState: Equatable {
        var d: PerformDeckUI
        var zoom, beatOffset, loopStart, loopEnd: Double
        var waveGen: UInt64
        var vocals, tables, accents: Int
        var hasWave: Bool
        var look = 0
        var practiceMode = false
    }

    func laneState(_ m: PerformModel) -> LaneState {
        // [vocals] a deck whose stems just got ready upgrades its guess
        let vr = VocalRegionStore.shared
        if deck < PerformStemsModel.decks { vr.checkUpgrade(uid: m.trackIDs[deck], stemsReady: PerformStemsModel.shared.deck[deck].ready) }
        let f = m.frame?.deck(deck), l = f?.loop
        let d = m.decks[deck]
        return LaneState(d: d, zoom: PerformWaveZoom.seconds(atRate: m.laneRate(deck)), beatOffset: f?.beatOffset ?? 0, loopStart: l?.start ?? -1, loopEnd: l?.end ?? -1,
                         waveGen: m.waveGen[deck], vocals: Int(vr.gen), tables: PerformWaveRenderer.tablesReady, accents: Int(PerformAccentStore.shared.gen),
                         hasWave: m.waveforms[deck] != nil, look: PerformWaveLook.gen, practiceMode: PracticeMode.shared.enabled)
    }

    /// All lanes in one pass: everything under the waveforms, each lane's waveform, everything over them. Two pipeline
    /// changes and 2 + lanes draws, whatever the number of decks.
    nonisolated static func encode(_ r: PerformWaveRenderer, _ lanes: [WaveLane], _ state: WaveRenderState, cb: MTLCommandBuffer, target: MTLTexture, size: CGSize) {
        guard let first = lanes.first else { return }
        let zoomed = first.input.kind == .zoom
        let W = Float(size.width), H = Float(size.height)
        // Rectangles: lanes that didn't change since the last frame keep theirs.
        if state.lanes.count != lanes.count { state.lanes = Array(repeating: WaveRenderState.Lane(), count: lanes.count) }
        for i in lanes.indices {
            let l = lanes[i], key = WaveRenderState.Key(version: l.version, deck: l.input.deck, y: l.y, height: l.height, width: W)
            if l.version != 0, state.lanes[i].key == key { continue }
            state.lanes[i].key = l.version == 0 ? nil : key
            var u: [PerformGPURect] = [], o: [PerformGPURect] = []
            swap(&u, &state.lanes[i].under); swap(&o, &state.lanes[i].over)   // reuse their storage
            laneRects(l, width: W, under: &u, over: &o)
            swap(&u, &state.lanes[i].under); swap(&o, &state.lanes[i].over)
        }
        let rb = state.rectBuffers[state.bufIndex]
        state.bufIndex = (state.bufIndex + 1) % state.rectBuffers.count
        let stride = MemoryLayout<PerformGPURect>.stride
        let out = rb.contents()
        var n = 0
        func put(_ a: [PerformGPURect]) {
            let k = min(a.count, state.capacity - n)
            guard k > 0 else { return }
            a.withUnsafeBytes { out.advanced(by: n * stride).copyMemory(from: $0.baseAddress!, byteCount: k * stride) }
            n += k
        }
        // Between the lanes: the window's background.
        let gapColor = SIMD4<Float>(hex: PerformColors.bg)
        for (a, b) in zip(lanes, lanes.dropFirst()) where b.y > a.y + a.height { put([PerformGPURect(SIMD4(-1, a.y + a.height, W + 1, b.y), gapColor)]) }
        for l in state.lanes { put(l.under) }
        let under = n
        for l in state.lanes { put(l.over) }
        state.uploaded = n * stride

        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = target
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].storeAction = .store
        let bg = SIMD4<Float>(hex: zoomed ? PerformColors.lane : PerformColors.bg)
        pass.colorAttachments[0].clearColor = MTLClearColor(red: Double(bg.x), green: Double(bg.y), blue: Double(bg.z), alpha: 1)
        guard let enc = cb.makeRenderCommandEncoder(descriptor: pass) else { return }
        var ru = SIMD4<Float>(W, H, zoomed ? 1 : 0, 0)
        func rects(_ from: Int, _ count: Int) {
            guard count > 0 else { return }
            enc.setRenderPipelineState(r.rectPipeline)
            enc.setVertexBytes(&ru, length: MemoryLayout<SIMD4<Float>>.stride, index: 0)
            enc.setVertexBuffer(rb, offset: from * stride, index: 1)
            enc.setFragmentTexture(r.atlas, index: 0)
            enc.setFragmentSamplerState(r.sampler, index: 0)
            enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: count)
        }
        rects(0, under)
        var piped = false
        for l in lanes {
            let inp = l.input
            guard !(inp.kind == .zoom && inp.hideWaveform), let bins = r.binsBuffer(deck: inp.deck, gen: inp.gen, waveform: inp.wave, now: inp.offscreen) else { continue }
            if !piped { enc.setRenderPipelineState(r.wavePipeline); piped = true }
            let (secPerPx, tStart) = timing(inp, width: W)
            let colDur = max(1, (secPerPx * bins.bps).rounded(.up)) / bins.bps
            let first = Int((tStart / colDur).rounded(.down)) - 1
            let cols = Int((Double(W) * secPerPx / colDur).rounded(.up)) + 3
            let pad: Float = inp.kind == .zoom ? 0 : 2 * Float(inp.scale)
            // x of the first column and the column width are worked out in doubles: seconds in a Float are 0.1 px
            // coarse late in a long track at the closest zoom.
            var u = PerformWaveUniforms(size: SIMD2(W, H), x0: Float((Double(first) * colDur - tStart) / secPerPx), colPx: Float(colDur / secPerPx),
                                 binsPerCol: Int32((colDur * bins.bps).rounded()),
                                 firstCol: Int32(first), cols: Int32(cols), binCount: Int32(bins.count),
                                 playheadX: inp.part == .whole ? Float((inp.ph - tStart) / secPerPx) : inp.part == .played ? 1e9 : -1e9,
                                 dim: inp.kind == .zoom ? 0.55 : 0.42, gain: inp.kind == .zoom ? 0.96 : 0.92,
                                 top: l.y + pad, height: l.height - 2 * pad, look: Float(inp.colours.rawValue), half: inp.kind == .overview ? 1 : 0)
            enc.setVertexBytes(&u, length: MemoryLayout<PerformWaveUniforms>.stride, index: 0)
            enc.setVertexBuffer(bins.buffer, offset: 0, index: 1)
            enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: inp.colours == .blended ? cols : cols * 3)   // [waveblend] one layer
        }
        rects(under, n - under)
        enc.endEncoding()
    }

    /// Time ↔ x of a lane: seconds per pixel, and the time at x = 0.
    nonisolated private static func timing(_ inp: WaveInput, width W: Float) -> (secPerPx: Double, tStart: Double) {
        switch inp.kind {
        case .zoom:
            let s = inp.zoom / Double(W)
            return (s, inp.ph - Double(W) / 2 * s)
        case .overview:
            return (max(inp.d.duration, 0.001) / Double(W), 0)
        }
    }

    /// A lane's rectangles in the whole picture's pixels: under its waveform (loop, axis, vocals) and over it (grid,
    /// markers, playhead).
    nonisolated private static func laneRects(_ lane: WaveLane, width W: Float, under: inout [PerformGPURect], over: inout [PerformGPURect]) {
        let inp = lane.input, kind = inp.kind, deck = inp.deck
        let H = lane.height, s = Float(inp.scale)
        let d = inp.d
        let ph = inp.ph
        let dur = max(d.duration, 0.001)

        let (secPerPx, tStart) = timing(inp, width: W)
        // [swcpu] The scrolling lane draws edges between pixels (`aa`: coverage in the shader), so lines move by the exact
        // step of each frame instead of standing still and then jumping a pixel. The overview stands still: whole
        // pixels, sharp.
        let aa = kind == .zoom
        func x(_ t: Double) -> Float { let v = Float((t - tStart) / secPerPx); return aa ? v : v.rounded() }

        var rects: [PerformGPURect] = []
        swap(&rects, &under)
        rects.removeAll(keepingCapacity: true)
        over.removeAll(keepingCapacity: true)
        func add(_ x0: Float, _ y0: Float, _ x1: Float, _ y1: Float, _ c: SIMD4<Float>, kind: Float = 0, uv: SIMD4<Float> = .zero) {
            guard rects.count < PerformWaveView.maxRects, x1 >= -20, x0 <= W + 20 else { return }
            rects.append(PerformGPURect(SIMD4(x0, y0, x1, y1), c, kind: kind, uv: uv))
        }

        let accent = SIMD4<Float>(hex: PerformColors.deck[max(deck, 0) % PerformColors.deck.count])
        let pad: Float = kind == .zoom ? 0 : 2 * s
        let laneTop = pad, laneH = H - 2 * pad

        // Practice Mode: blank the scrolling lane entirely (center axis only, no moving cues/grid/waveform/playhead).
        if kind == .zoom, inp.hideWaveform {
            let axis = laneTop + laneH / 2
            add(0, axis - 0.5 * s, W, axis + 0.5 * s, SIMD4(1, 1, 1, 0.06))
            swap(&rects, &under)
            if lane.y != 0 { shift(&under, lane.y) }
            return
        }

        // Loop region (under the waveform).
        if let l = inp.loop, d.loaded {
            add(x(l.start), 0, x(l.end), H, accent.alpha(0.16))
            add(x(l.start), 0, x(l.start) + s, H, accent.alpha(0.8))
            add(x(l.end) - s, 0, x(l.end), H, accent.alpha(0.8))
        }
        // Centre axis ([wavehalf] an overview's columns stand on the bottom edge: its line is there).
        let axis = kind == .zoom ? laneTop + laneH / 2 : laneTop + laneH - 0.5 * s
        add(0, axis - 0.5 * s, W, axis + 0.5 * s, SIMD4(1, 1, 1, 0.06))
        // [vocals] Vocal regions: a translucent band under the waveform (so beat lines, cues and the playhead stay on
        // top), a strip along the top edge, and edges; dashed strip and edges when guessed from the mix.
        if d.loaded {
            for r in VRLane.rects(inp.vocals, zoom: kind == .zoom, tStart: tStart, secPerPx: secPerPx, width: W, top: laneTop, height: laneH, scale: s)
            where rects.count < PerformWaveView.maxRects - 200 {
                rects.append(r)
            }
        }
        swap(&rects, &under)   // `under` is done; `rects` is empty
        swap(&rects, &over)

        // [waveread] Beat grid (zoomed only), in three weights: short beat ticks, a line for each bar, and a bold line
        // with its bar number every four bars. What stands closer together than a few points fades out (`WaveGrid`):
        // beats first, then bars, so the far zooms show the phrases alone, and nothing appears or goes at once.
        if kind == .zoom, d.loaded {
            let white = SIMD4<Float>(1, 1, 1, 1), dark = SIMD4<Float>(hex: 0x020814)
            let dh = min(9 * s, H * 0.2), dw = dh * PerformWaveRenderer.digitAspect
            // weight: 0 beat, 1 bar, 2 every fourth bar, 3 every sixteenth (`number` > 0: its bar number)
            func line(_ bx: Float, _ weight: Int, _ lv: WaveGrid.Levels, number: Int, unsure: Bool) {
                let a: Float = unsure ? 0.35 : 1
                switch weight {
                case 2, 3:
                    // Bold and numbered; a fourth bar among crowded ones goes back to a plain bar line.
                    let p: Float = weight == 3 ? 1 : lv.phrase
                    let half = (0.5 + 0.5 * p) * s
                    add(bx - half, 0, bx + half, H, white.alpha((0.30 + 0.20 * p) * a))
                    guard number > 0, p > 0.02 else { return }
                    let n = WaveGrid.digitCount(number), x0 = bx + 3 * s, y0 = H - dh - 2 * s
                    add(x0 - 1 * s, y0 - 1 * s, x0 + Float(n) * dw + 1 * s, H - 1 * s, dark.alpha(0.7 * p))
                    var div = 1
                    for _ in 1..<n { div *= 10 }
                    for k in 0..<n {
                        add(x0 + Float(k) * dw, y0, x0 + Float(k + 1) * dw, y0 + dh, white.alpha(0.85 * p), kind: 1, uv: PerformWaveRenderer.digitUV(number / div % 10))
                        div /= 10
                    }
                case 1:
                    if lv.bar > 0.004 { add(bx - 0.5 * s, 0, bx + 0.5 * s, H, white.alpha(0.30 * lv.bar * a)) }
                default:
                    guard lv.beat > 0.004 else { return }
                    add(bx - 0.5 * s, 0, bx + 0.5 * s, H * 0.14, white.alpha(0.22 * lv.beat * a))
                    add(bx - 0.5 * s, H * 0.86, bx + 0.5 * s, H, white.alpha(0.22 * lv.beat * a))
                }
            }
            if let beats = inp.beats {
                // [sync] Dynamic grid: each beat where it is; low-confidence beats greyed. Its bars are counted from the
                // even grid's first downbeat (which line is the bold one; the lines themselves stand on the real beats).
                if beats.count >= 2, beats.count <= 4000, let first = beats.first, let last = beats.last {
                    let len = max((last.time - first.time) / Double(beats.count - 1), 0.05)
                    let lv = WaveGrid.levels(beatPt: len / secPerPx / Double(s))
                    let barLen = (d.bpm.map { 60 / $0 } ?? len) * 4
                    for b in beats where b.time >= 0 && b.time <= dur && rects.count < PerformWaveView.maxRects - 60 {
                        if b.inBar != 1 { if lv.step == 1 { line(x(b.time), 0, lv, number: 0, unsure: b.unsure) }; continue }
                        let bar = Int(((b.time - inp.beatOffset) / barLen).rounded())
                        let phrase = bar % 4 == 0
                        if phrase || lv.step <= 4 { line(x(b.time), bar % 16 == 0 ? 3 : phrase ? 2 : 1, lv, number: phrase && bar >= 0 ? bar + 1 : 0, unsure: b.unsure) }
                    }
                }
            } else if let bpm = d.bpm, bpm > 0 {
                let len = 60 / bpm
                let off = inp.beatOffset
                let tEnd = tStart + Double(W) * secPerPx
                let lv = WaveGrid.levels(beatPt: len / secPerPx / Double(s))
                let step = lv.step
                var n = Int(((tStart - off) / len / Double(step)).rounded(.up)) * step
                while true {
                    let t = off + Double(n) * len
                    if t > tEnd || rects.count > PerformWaveView.maxRects - 60 { break }
                    if t >= 0 && t <= dur { line(x(t), WaveGrid.weight(beat: n), lv, number: WaveGrid.barNumber(beat: n) ?? 0, unsure: false) }
                    n += step
                }
            }
        }

        // [accents] Accent markers (only when toggled on in Perform): short ticks under the top beat ticks.
        if kind == .zoom, d.loaded, let acc = inp.accents {
            let tEnd = tStart + Double(W) * secPerPx
            for a in acc where a.t >= tStart && a.t <= tEnd && rects.count < PerformWaveView.maxRects - 60 {
                let ax = x(a.t)
                add(ax - 1 * s, H * 0.15, ax + 1 * s, H * 0.30, SIMD4(a.rgb.x, a.rgb.y, a.rgb.z, a.alpha))
            }
        }

        // Track edges in the zoomed view.
        if kind == .zoom, d.loaded {
            if x(0) > 0 { add(0, 0, x(0), H, SIMD4(0, 0, 0, 0.35)) }
            if x(dur) < W { add(x(dur), 0, W, H, SIMD4(0, 0, 0, 0.35)) }
        }

        // [waveread] A deck that isn't the one heard: its lane at about half brightness (waveform, grid, regions). The
        // cue marks and the playhead after this stay as bright as ever.
        if kind == .zoom, inp.bright < 0.999 { add(-1, 0, W + 1, H, SIMD4(0, 0, 0, 1 - inp.bright)) }

        // Cue point (yellow triangle + line).
        if d.loaded {
            let cx = x(d.cuePoint)
            let tw: Float = (kind == .zoom ? 7 : 5) * s
            let y0: Float = 0
            add(cx - 0.5 * s, 0, cx + 0.5 * s, H, SIMD4<Float>(hex: PerformColors.cue, alpha: 0.55))
            add(cx - tw, y0, cx + tw, y0 + tw * 1.1, SIMD4<Float>(hex: PerformColors.cue), kind: 2)
            if kind == .zoom { add(cx - tw, H - tw * 1.1, cx + tw, H, SIMD4<Float>(hex: PerformColors.cue), kind: 3) }
        }

        // Hot cues: a solid line and a big numbered flag, both in the pad's color with a dark edge around them, so they
        // read over a bright waveform. [waveread] The flag hangs from the top edge; on the scrolling lanes the cue point keeps
        // its yellow triangles, top and bottom, so a hot cue set on it never hides it.
        if d.loaded {
            let fh = min((kind == .zoom ? 17 : 12) * s, H * 0.7)
            let fw = fh * 0.95, line: Float = (kind == .zoom ? 1.25 : 0.75) * s, edge: Float = (kind == .zoom ? 2 : 1) * s
            let dark = SIMD4<Float>(hex: 0x020814)
            for i in 0..<8 {
                guard let t = d.hotcues[i] else { continue }
                let hx = x(t)
                let c = SIMD4<Float>(hex: PerformColors.pads[i])
                let f = WaveGrid.cueFlag(x: hx, laneHeight: H, flagHeight: fh, line: line, top: true)   // [wavehalf] the overview too: its columns stand on the bottom edge, which a flag there would hide
                let fy = f.y, fx0 = f.x
                add(hx - line - edge, 0, hx + line + edge, H, dark.alpha(0.8))
                add(fx0 - edge, max(fy - edge, 0), fx0 + fw + edge, min(fy + fh + edge, H), dark)   // inside its own lane
                add(hx - line, 0, hx + line, H, c)
                add(fx0, fy, fx0 + fw, fy + fh, c)
                add(fx0 + fw * 0.06, fy + fh * 0.03, fx0 + fw * 0.94, fy + fh * 0.97, dark, kind: 1, uv: PerformWaveRenderer.cueUV(i))
            }
        }

        // [xdjaz] Slip shadow playhead: where the deck lands when the scratch / loop / reverse ends. Dashed violet
        // line, drawn only while it has drifted away from the real playhead.
        if inp.part == .whole, d.loaded, let sp = d.slipPosition, abs(sp - ph) > 0.02 {
            let sx = x(sp)
            let c = SIMD4<Float>(hex: 0xA48BFF)
            let dash: Float = 6 * s
            var y: Float = 0
            while y < H { add(sx - 1 * s, y, sx + 1 * s, min(y + dash, H), c.alpha(0.9)); y += dash * 2 }
            add(sx - 4 * s, 0, sx + 4 * s, 3 * s, c)
        }

        // Playhead.
        let phx: Float = kind == .zoom ? W / 2 : x(ph)
        if inp.part == .whole, d.status != .empty {
            add(phx - 5 * s, 0, phx + 5 * s, H, (kind == .zoom ? SIMD4<Float>(1, 1, 1, 0.10) : accent.alpha(0.18)))
            add(phx - 1 * s, 0, phx + 1 * s, H, kind == .zoom ? SIMD4<Float>(1, 1, 1, 0.95) : accent)
        }
        if inp.part == .whole, inp.hover, kind == .overview, let hx = inp.hoverX {
            add(Float(hx) * s - 0.5 * s, 0, Float(hx) * s + 0.5 * s, H, SIMD4(1, 1, 1, 0.35))
        }

        over = rects
        if lane.y != 0 { shift(&under, lane.y); shift(&over, lane.y) }
    }

    /// Down by the lane's place in the picture (kind 5's dash phase too: it counts in picture pixels).
    nonisolated private static func shift(_ a: inout [PerformGPURect], _ y: Float) {
        for i in a.indices {
            a[i].r.y += y; a[i].r.w += y
            if a[i].k.x > 4.5 { a[i].uv.z += y }
        }
    }

    // MARK: mouse

    private var downX: CGFloat?
    private var downTime = 0.0
    private var dragging = false
    private var hover = false
    private var hoverX: CGFloat?
    /// [sync] Reused buffer for the dynamic grid's beats.
    private var beatBuf: [GridBeat] = []
    private var tracking: NSTrackingArea?

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let t = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow, .inVisibleRect],
                               owner: self, userInfo: nil)
        addTrackingArea(t)
        tracking = t
    }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: kind == .zoom ? .openHand : .pointingHand)
    }

    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false; hoverX = nil; if kind == .overview { model?.wake() } }
    override func mouseMoved(with e: NSEvent) { hoverX = kind == .overview ? convert(e.locationInWindow, from: nil).x : nil; if kind == .overview { model?.wake() } }

    private func time(atX px: CGFloat) -> Double? {
        guard let m = model, m.decks[deck].loaded else { return nil }
        let d = m.decks[deck]
        switch kind {
        case .zoom:
            return m.playhead[deck] + Double(px - bounds.width / 2) * PerformWaveZoom.seconds(atRate: m.laneRate(deck)) / Double(bounds.width)
        case .overview:
            return Double(px / max(bounds.width, 1)) * d.duration
        }
    }

    /// [swperf] Holding a playing deck's zoomed lane holds the music (`PerformWaveGrab`): from the first drag, or after
    /// `holdDelay` without moving (a quick click still jumps).
    static let holdDelay = 0.06
    private(set) lazy var grab = PerformWaveGrab { [weak self] in self?.dragEnded() }
    private var holdTimer: Timer?
    private var grabX: CGFloat = 0
    private var handCursor = false

    override func mouseDown(with e: NSEvent) {
        model?.wake()   // [uifix] full frame rate while you touch it
        dragEnded()     // a mouse-up that never came
        let p = convert(e.locationInWindow, from: nil)
        downX = p.x
        dragging = false
        downTime = model?.playhead[deck] ?? 0
        guard kind == .zoom else { return }
        NSCursor.closedHand.push(); handCursor = true
        guard let m = model, m.decks[deck].playing else { return }
        let t = Timer(timeInterval: Self.holdDelay, repeats: false) { [weak self] _ in MainActor.assumeIsolated { self?.hold(at: p.x) } } // ADR-0003
        RunLoop.main.add(t, forMode: .common)
        holdTimer = t
    }

    private func hold(at x: CGFloat) {
        holdTimer?.invalidate(); holdTimer = nil
        guard downX != nil, grab.deck == nil, let m = model, m.decks[deck].playing, let e = m.engine else { return }
        if grab.begin(deck, engine: e) { grabX = x; dragging = true; m.wake() }
    }

    override func mouseDragged(with e: NSEvent) {
        model?.wake()   // [uifix] full frame rate while you touch it
        guard let m = model, let x0 = downX else { return }
        let p = convert(e.locationInWindow, from: nil)
        if !dragging && abs(p.x - x0) < 1.5 { return }
        switch kind {
        case .zoom:
            // Grab the waveform: drag right pulls the music back.
            if grab.deck == nil, m.decks[deck].playing { hold(at: x0) }
            let perPoint = PerformWaveZoom.seconds(atRate: m.laneRate(deck)) / Double(max(bounds.width, 1))
            if grab.deck != nil { grab.move(to: -Double(p.x - grabX) * perPoint) }
            else if !m.decks[deck].playing { m.scrub(deck, to: downTime - Double(p.x - x0) * perPoint) }
        case .overview:
            if let t = time(atX: min(max(p.x, 0), bounds.width)) { m.scrub(deck, to: t) }
        }
        dragging = true
    }

    override func mouseUp(with e: NSEvent) {
        let click = downX != nil && !dragging
        dragEnded()
        guard click, let m = model else { return }
        let p = convert(e.locationInWindow, from: nil)
        if let t = time(atX: p.x) { m.jump(deck, to: t) }
    }

    private func dragEnded() {
        holdTimer?.invalidate(); holdTimer = nil
        grab.end()
        if handCursor { NSCursor.pop(); handCursor = false }
        downX = nil; dragging = false
    }

    override func viewWillMove(toWindow w: NSWindow?) {
        super.viewWillMove(toWindow: w)
        if w == nil { dragEnded() }
    }
    override func viewDidHide() { super.viewDidHide(); dragEnded() }

    override func scrollWheel(with e: NSEvent) {
        model?.wake()   // [uifix] full frame rate while you touch it
        guard kind == .zoom else { super.scrollWheel(with: e); return }
        PerformWaveZoom.scroll(e)
    }

    /// [fourdeck] Trackpad pinch on the zoom lanes: pinch out = zoom in (same 2–256 s clamp).
    override func magnify(with e: NSEvent) {
        model?.wake()   // [uifix] full frame rate while you touch it
        guard kind == .zoom else { super.magnify(with: e); return }
        PerformWaveZoom.pinch(e)
    }
}

extension PerformModel {
    /// The tempo a deck's zoomed lane is drawn at. A synced deck's own rate bends a few percent while it eases back into
    /// phase, which would stretch its whole lane: the leader's tempo is where it is going, and stands still.
    func laneRate(_ d: Int) -> Double {
        let me = decks[d]
        guard let l = syncLeader(of: d), !me.gridDynamic, !decks[l].gridDynamic,
              let a = me.bpm, let b = decks[l].bpm, a > 0, b > 0, me.rate > 0 else { return me.rate }
        var r = decks[l].rate * b / a
        guard r > 0, r.isFinite else { return me.rate }
        r *= pow(2, log2(me.rate / r).rounded())   // half or double time
        return abs(r / me.rate - 1) < 0.06 ? r : me.rate
    }
}

/// What one waveform frame needs, copied on the main thread and drawn on the render queue.
struct WaveInput: @unchecked Sendable {
    var kind: PerformWaveView.Kind
    var deck: Int
    var d: PerformDeckUI
    var ph: Double
    var zoom: Double
    var beatOffset: Double
    /// [sync] The selected grid's beats around the playhead (time, place in bar, unsure); nil =
    /// draw the even grid from bpm + beatOffset.
    var beats: [GridBeat]? = nil
    /// [accents] Accent ticks of the deck's track (nil = off).
    var accents: [PerformAccentTick]? = nil
    var loop: (start: Double, end: Double)?
    var gen: UInt64
    var wave: Waveform?
    var hover: Bool
    var hoverX: CGFloat?
    var scale: CGFloat
    /// [perfwave] Snapshot rendering (drawn once, synchronously): zoom levels are built on the spot.
    var offscreen = false
    /// Practice Mode hides moving zoomed lanes (waveform bars, beat grid, vocals, accents, loop, cues, playhead).
    var hideWaveform = false
    /// [vocals] Vocal regions of the deck's track (nil = toggled off / not loaded yet).
    var vocals: [VRBand]? = nil
    /// [swcpu] An overview's still pictures: all in the unplayed or the played colours, without playhead, slip shadow and
    /// hover line (those are layers).
    enum Part: Sendable { case whole, unplayed, played }
    var part = Part.whole
    /// [waveread] The lane's brightness (1 = full; a deck that isn't heard is dimmed) and the old all-blue waveform.
    var bright: Float = 1
    var colours = PerformWaveLook.Colours.bands
}

/// [waveread] How the waveforms look: a colour per band (or the old blues), and whether decks that aren't heard are
/// dimmed. Settings › Waveforms; FastPrefs. `gen` changes with either (part of every waveform's redraw signature).
@MainActor
enum PerformWaveLook {
    static let dimKey = "perform.wave.dimIdle", blueKey = "perform.wave.blue", coloursKey = "perform.wave.colours"
    /// [waveblend] How a waveform is coloured (raw value = the shader's `look`): a layer per band (bass blue, mids
    /// amber, highs white), the old three blues, or one shape whose colour is a mix of what sounds there.
    enum Colours: Int, Sendable, CaseIterable { case bands = 0, blue = 1, blended = 2 }
    /// What a saved choice loads as: the new key if it holds one; else "Blue" where the earlier Blue switch was on;
    /// else Blended.
    nonisolated static func loadedColours(saved: Int?, oldBlue: Bool?) -> Colours {
        saved.flatMap(Colours.init(rawValue:)) ?? (oldBlue == true ? .blue : .blended)
    }
    static var colours: Colours = PerformModel.isSnapshot
        ? (snapshotFlags.contains("blue") ? .blue : snapshotFlags.contains("bands") ? .bands : .blended)
        : loadedColours(saved: FastPrefs.read(coloursKey) as Int?, oldBlue: FastPrefs.read(blueKey) as Bool?) {
        didSet {
            guard colours != oldValue else { return }
            gen += 1
            if !PerformModel.isSnapshot { FastPrefs.store.set(colours.rawValue, forKey: coloursKey) }
            PerformModel.shared.wake()
        }
    }
    /// Snapshots: SUMMIT_SNAPSHOT_WAVE=bands,nodim,zoom=64 (in memory only, nothing is saved).
    nonisolated static let snapshotFlags: [String] = (ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_WAVE"] ?? "").split(separator: ",").map(String.init)
    static var dimIdle: Bool = PerformModel.isSnapshot ? !snapshotFlags.contains("nodim") : (FastPrefs.read(dimKey) as Bool?) ?? true {
        didSet { if dimIdle != oldValue { changed(dimKey, dimIdle) } }
    }
    private(set) static var gen = 0
    private static func changed(_ key: String, _ v: Bool) {
        gen += 1
        if !PerformModel.isSnapshot { FastPrefs.store.set(v, forKey: key) }
        PerformModel.shared.wake()
    }

    /// Bit d = deck d is heard.
    static func liveMask(_ m: PerformModel) -> Int {
        guard dimIdle else { return 0 }
        var live = 0
        for d in 0..<m.deckCount where isLive(playing: m.decks[d].playing, volume: m.decks[d].volume) { live |= 1 << d }
        return live
    }

    /// A lane's full fade between dimmed and full, seconds.
    nonisolated static let fade = 0.15
    nonisolated static let dimmed: Float = 0.5
    /// Is a deck heard: playing, with its channel fader up.
    nonisolated static func isLive(playing: Bool, volume: Double) -> Bool { playing && volume > 0.02 }
    /// The brightness a deck's lane goes to. `live`: bit d = deck d is heard. Nothing is dimmed while no deck is heard
    /// (loading and cueing before the first track plays), or with the setting off.
    nonisolated static func brightness(dimIdle: Bool, live: Int, deck: Int) -> Float {
        dimIdle && live != 0 && live & (1 << deck) == 0 ? dimmed : 1
    }
    /// One frame of the fade: `from` towards `to`, `dt` seconds later.
    nonisolated static func step(_ from: Float, to: Float, dt: Double) -> Float {
        guard from.isFinite else { return to }
        let d = Float(min(max(dt, 0), 0.1) / fade) * (1 - dimmed)
        return from < to ? min(to, from + d) : max(to, from - d)
    }
}

/// [waveread] The beat grid's three weights and the cue flags' place, as plain functions (tests).
enum WaveGrid {
    /// How strongly lines `pt` points apart are drawn: not at all at `lo` or closer, fully from `hi`.
    static func fade(_ pt: Double, _ lo: Double, _ hi: Double) -> Float { Float(min(max((pt - lo) / (hi - lo), 0), 1)) }
    struct Levels: Equatable {
        var beat, bar: Float
        /// How much a line every fourth bar is bold and numbered (the rest: a plain bar line).
        var phrase: Float
        /// Beats between the lines that are drawn at all: 1 (every beat), 4 (bars) or 16 (phrases).
        var step: Int
    }
    /// From the distance between two beats in points. Beat ticks fade out between 12 and 5 pt, bar lines between 20 and
    /// 10 pt from bar to bar. A line every four bars always stands; it is bold with its bar number from 60 pt apart, and
    /// below 30 pt a plain line, when only every sixteenth bar is bold and numbered (the far zooms).
    static func levels(beatPt: Double) -> Levels {
        let beat = fade(beatPt, 5, 12), bar = fade(beatPt * 4, 10, 20)
        return Levels(beat: beat, bar: bar, phrase: fade(beatPt * 16, 30, 60), step: beat > 0 ? 1 : bar > 0 ? 4 : 16)
    }
    /// Beat `n` counted from the first downbeat: 0 a beat, 1 a bar's first, 2 the first of every fourth bar, 3 of every
    /// sixteenth.
    static func weight(beat n: Int) -> Int { n % 64 == 0 ? 3 : n % 16 == 0 ? 2 : n % 4 == 0 ? 1 : 0 }
    /// The bar number written at beat `n` (bars 1, 5, 9, …); none before the first downbeat or elsewhere.
    static func barNumber(beat n: Int) -> Int? { n >= 0 && n % 16 == 0 ? n / 4 + 1 : nil }
    static func digitCount(_ v: Int) -> Int { v < 10 ? 1 : v < 100 ? 2 : v < 1000 ? 3 : 4 }
    /// A hot cue's flag: its top-left corner. It starts on its line and hangs from the lane's top edge (`top`) or stands
    /// on its bottom edge.
    static func cueFlag(x: Float, laneHeight H: Float, flagHeight fh: Float, line: Float, top: Bool) -> (x: Float, y: Float) {
        (x - line, top ? 0 : H - fh)
    }
}

/// [swcpu] One lane of a picture: what it shows and where (pixels from the top).
struct WaveLane: @unchecked Sendable {
    var input: WaveInput
    var y: Float
    var height: Float
    /// Same number = same picture as last frame (its rectangles are kept); 0 = it moves.
    var version: UInt64 = 0
}

/// The lanes' GPU scratch, touched only on the render queue (or by one synchronous offscreen picture).
final class WaveRenderState: @unchecked Sendable {
    struct Key: Equatable { var version: UInt64; var deck: Int; var y, height, width: Float }
    struct Lane { var key: Key?; var under: [PerformGPURect] = []; var over: [PerformGPURect] = [] }
    var lanes: [Lane] = []
    let rectBuffers: [MTLBuffer]
    let capacity: Int
    var bufIndex = 0
    /// Bytes written for the last frame (tests).
    var uploaded = 0
    let inflight = DispatchSemaphore(value: 2)
    /// [perfwave] The render queue: drawable waits never hold up the main thread or the waveform clock.
    let queue = DispatchQueue(label: "perform.waveform", qos: .userInteractive)

    /// [r36] The frames can end up one or two refreshes behind (the first ones of a new layout, a hitch) and stay there:
    /// one is made per refresh and one is shown. Every frame then waits for a drawable and the next hitch is a held
    /// frame, again and again (six decks: 13-19 in 10 s). So after a few late ones in a row one frame is left out, and
    /// the line is short again. Asked less and less often where it doesn't help.
    private let lateLock = NSLock()
    private var late = 0, good = 0, leaveOut = false, leftOutAt = 0.0, pause = 0.25
    /// Render queue: how long this frame waited for its drawable.
    func waited(_ s: Double, now: Double) {
        lateLock.lock(); defer { lateLock.unlock() }
        if s < 0.003 { late = 0; good += 1; if good > 240 { pause = 0.25 }; return }
        late += 1; good = 0
        if late >= 6, !leaveOut, now - leftOutAt > pause { leaveOut = true; leftOutAt = now; late = 0; pause = min(pause * 2, 60) }
    }
    /// The clock: leave this frame out?
    func takeLeaveOut() -> Bool {
        lateLock.lock(); defer { lateLock.unlock() }
        guard leaveOut else { return false }
        leaveOut = false
        return true
    }

    init?(_ device: MTLDevice, lanes n: Int, buffers: Int) {
        capacity = 2 * PerformWaveView.maxRects * max(n, 1) + 8
        let len = MemoryLayout<PerformGPURect>.stride * capacity
        rectBuffers = (0..<buffers).compactMap { _ in device.makeBuffer(length: len, options: .storageModeShared) }
        guard rectBuffers.count == buffers else { return nil }
    }
}

/// [wavesmooth] What each zoomed waveform frame showed and when it reached the glass (real-window smoothness tests;
/// `PerformWaveTrace.active`, nil in the app: no cost). Per presented frame: the display-link target time the frame was
/// computed for, the smoothed playhead it drew, the engine's unsmoothed position at that time, the scroll offset in
/// drawable pixels, and `MTLDrawable.presentedTime` (0 = never shown).
final class PerformWaveTrace: @unchecked Sendable {
    nonisolated(unsafe) static var active: PerformWaveTrace?
    struct Frame: Sendable {
        var deck: Int
        var target, ph, raw, px, presented: Double
    }
    private let lock = NSLock()
    private var frames: [Frame] = []
    private var skips = [Int](repeating: 0, count: 8)
    func add(_ f: Frame, presented: Double) { var f = f; f.presented = presented; lock.lock(); frames.append(f); lock.unlock() }
    func skip(_ deck: Int) { lock.lock(); if deck < skips.count { skips[deck] += 1 }; lock.unlock() }
    func read() -> (frames: [Frame], skips: [Int]) { lock.lock(); defer { lock.unlock() }; return (frames, skips) }
}

/// [perfwave] Waveform frame timing for the budget tests (`PerformWaveStats.active`; nil in the app: no cost). Per
/// drawn frame of a waveform view: queued on the main thread → encoded on the render queue → done on the GPU.
final class PerformWaveStats: @unchecked Sendable {
    nonisolated(unsafe) static var active: PerformWaveStats?
    /// One drawn frame's timestamps (CACurrentMediaTime): queued on main, picked up on the render queue, drawable
    /// obtained (`nextDrawable`), encoded, done on the GPU.
    struct Frame: Sendable {
        var queued, started, drawable, encoded, done: Double
        /// [swcpu] Lanes drawn, and bytes of rectangles written, in this frame (one drawable, encoder and commit).
        var lanes = 1, bytes = 0
        var queueMs: Double { (started - queued) * 1000 }
        var drawableMs: Double { (drawable - started) * 1000 }
        var encodeMs: Double { (encoded - drawable) * 1000 }
        var gpuMs: Double { (done - encoded) * 1000 }
        var totalMs: Double { (done - queued) * 1000 }
        /// What the app's own work costs: everything except waiting for a drawable.
        var workMs: Double { totalMs - drawableMs }
    }
    private let lock = NSLock()
    private var frames: [Frame] = []
    private var skipped = 0

    func add(_ f: Frame) { lock.lock(); frames.append(f); lock.unlock() }
    func skip() { lock.lock(); skipped += 1; lock.unlock() }
    func read() -> (frames: [Frame], skipped: Int) {
        lock.lock(); defer { lock.unlock() }
        return (frames, skipped)
    }
}
