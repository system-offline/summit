import AppKit
import Metal
import PerformEngine
import QuartzCore
import SummitUI
import SwiftUI

/// Zoom of the scrolling waveforms (seconds across the lane), shared by both decks so beats line up. 2–64 s.
@MainActor
enum PerformWaveZoom {
    static var seconds: Double = {
        let v = (FastPrefs.read("perform.zoom") as Double?) ?? 0
        return v >= 2 && v <= 64 ? v : 8
    }() {
        didSet {
            guard seconds != oldValue else { return }
            PerformModel.shared.wake()   // [uifix]
            // [swcpu] Every scroll step wrote `UserDefaults.standard`, which re-evaluates every @AppStorage view in the
            // app: FastPrefs, once the zooming pauses.
            save?.invalidate()
            save = Timer.scheduledTimer(withTimeInterval: 0.4, repeats: false) { _ in
                MainActor.assumeIsolated { FastPrefs.store.set(seconds, forKey: "perform.zoom") }
            }
        }
    }
    private static var save: Timer?
    static func zoom(by factor: Double) { seconds = min(max(seconds * factor, 2), 64) }
}

/// One Metal waveform: `.zoom` (scrolling, playhead centred, beat grid) or `.overview` (whole track). Drawn from the
/// display-link callback (PerformFrameSink); skips the GPU entirely when nothing visible changed. Click jumps (on the beat
/// while playing), drag scrubs, scroll zooms.
@MainActor
final class PerformWaveView: NSView, PerformFrameSink {
    enum Kind { case zoom, overview }
    let kind: Kind
    let deck: Int
    weak var model: PerformModel?

    private let renderer = PerformWaveRenderer.shared
    private var metalLayer: CAMetalLayer?
    nonisolated private let state = WaveRenderState()
    private var inflight: DispatchSemaphore { state.inflight }
    private var lastSig: [Double] = []
    nonisolated static let maxRects = 640

    // Snapshot mode: render offscreen and draw as an image (cacheDisplay can't see CAMetalLayer contents).
    private let offscreen = PerformModel.isSnapshot

    init(kind: Kind, deck: Int) {
        self.kind = kind
        self.deck = deck
        super.init(frame: .zero)
        state.rects.reserveCapacity(Self.maxRects)
        if let r = renderer {
            for _ in 0..<3 {
                if let b = r.device.makeBuffer(length: MemoryLayout<PerformGPURect>.stride * Self.maxRects, options: .storageModeShared) {
                    state.rectBuffers.append(b)
                }
            }
        }
        if !offscreen, let r = renderer {
            let l = CAMetalLayer()
            l.device = r.device
            l.pixelFormat = PerformWaveRenderer.pixelFormat
            l.framebufferOnly = true
            l.maximumDrawableCount = 3
            l.isOpaque = true
            l.displaySyncEnabled = true
            l.presentsWithTransaction = false
            l.needsDisplayOnBoundsChange = false
            l.backgroundColor = NSColor(Color(hex: PerformColors.lane)).cgColor
            layer = l
            wantsLayer = true
            metalLayer = l
        } else {
            wantsLayer = true
            // [vocals] snapshots: redraw when vocal regions arrive
            NoteObservers.of(self).on(VocalRegionStore.changed, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.needsDisplay = true }
            }
        }
        layerContentsRedrawPolicy = .never
    }

    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            model?.addSink(self)
            updateScale()
        } else {
            model?.removeSink(self)
            PerformWaveClock.shared.release(ObjectIdentifier(self))   // [wavesmooth]
        }
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        updateScale()
    }

    override func setFrameSize(_ s: NSSize) {
        super.setFrameSize(s)
        updateScale()
        lastSig = []
        if offscreen { needsDisplay = true } else { model.map(render) }
    }

    private var scale: CGFloat { window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2 }

    private func updateScale() {
        guard let l = metalLayer else { return }
        l.contentsScale = scale
        let px = CGSize(width: max(1, bounds.width * scale), height: max(1, bounds.height * scale))
        if l.drawableSize != px { l.drawableSize = px }
    }

    // MARK: per frame

    func render(_ m: PerformModel) {
        if offscreen { needsDisplay = true; return }
        guard let r = renderer, let l = metalLayer, bounds.width > 1, bounds.height > 1 else { return }
        // [wavesmooth] A playing zoomed lane scrolls on the waveform clock's own display link (off the main thread), so a
        // busy main run-loop pass can't hold a frame on screen: here it only hands over what to draw.
        let clock = PerformWaveClock.shared
        if kind == .zoom, clock.enabled, let f = m.frame?.deck(deck), f.isPlaying, !f.scratching, let e = m.engineForGrid {
            clock.post(id: ObjectIdentifier(self), view: self, engine: e, layer: l, state: state, input: input(m), size: l.drawableSize)
            lastSig = []
            return
        }
        if kind == .zoom { clock.release(ObjectIdentifier(self)) }
        let sig = signature(m)
        if sig == lastSig { return }
        let stats = PerformWaveStats.active   // [perfwave] nil in the app
        let trace = kind == .zoom ? PerformWaveTrace.active : nil   // [wavesmooth] nil in the app
        if inflight.wait(timeout: .now()) == .timedOut { stats?.skip(); trace?.skip(deck); return }
        lastSig = sig
        let tRaw = trace == nil ? 0 : (m.frame?.deck(deck).position(at: m.time) ?? 0)
        nonisolated(unsafe) let layer = l
        Self.submit(r, layer: layer, state: state, input: input(m), size: l.drawableSize, target: m.time, raw: tRaw, stats: stats, trace: trace)
    }

    /// Draw one frame on the lane's render queue (`state.inflight` already taken). Main thread or the waveform clock.
    nonisolated static func submit(_ r: PerformWaveRenderer, layer: CAMetalLayer, state st: WaveRenderState, input inp: WaveInput,
                                   size: CGSize, target tTarget: Double, raw tRaw: Double, stats: PerformWaveStats?, trace: PerformWaveTrace?) {
        // Never block the main thread: drawing (nextDrawable + encode) happens on the render queue; if it's still
        // busy with the previous frame of this view, the caller skipped this one.
        let queued = stats == nil ? 0 : CACurrentMediaTime()
        nonisolated(unsafe) let layer = layer
        // [crashaudit] No view on the render queue: a strong view there could make it the last owner of this NSView
        // when the deck leaves the window mid-frame, and NSView must not be deallocated off the main thread.
        st.queue.async {
            let started = stats == nil ? 0 : CACurrentMediaTime()
            guard let drawable = layer.nextDrawable(), let cb = r.queue.makeCommandBuffer() else { st.inflightSignal(); return }
            let got = stats == nil ? 0 : CACurrentMediaTime()
            Self.encode(r, inp, st, cb: cb, target: drawable.texture, size: size)
            if let trace {
                let rec = PerformWaveTrace.Frame(deck: inp.deck, target: tTarget, ph: inp.ph, raw: tRaw,
                                                 px: inp.ph / (inp.zoom / Double(size.width)), presented: 0)
                drawable.addPresentedHandler { d in trace.add(rec, presented: d.presentedTime) }
            }
            cb.present(drawable)
            if let stats {
                let encoded = CACurrentMediaTime()
                cb.addCompletedHandler { _ in
                    stats.add(.init(queued: queued, started: started, drawable: got, encoded: encoded, done: CACurrentMediaTime()))
                    st.inflightSignal()
                }
            } else {
                cb.addCompletedHandler { _ in st.inflightSignal() }
            }
            cb.commit()
        }
    }

    private func input(_ m: PerformModel) -> WaveInput {
        let f = m.frame?.deck(deck)
        var inp = WaveInput(kind: kind, deck: deck, d: m.decks[deck], ph: m.playhead[deck], zoom: PerformWaveZoom.seconds,
                         beatOffset: f?.beatOffset ?? 0, loop: f?.loop.map { ($0.start, $0.end) },
                         gen: m.waveGen[deck], wave: m.waveforms[deck], hover: hover, hoverX: hoverX, scale: scale)
        inp.offscreen = offscreen
        inp.vocals = VocalRegionStore.shared.bands(uid: m.trackIDs[deck])   // [vocals] nil while toggled off
        // [sync] Dynamic grids: the real beats (and grey lines where the grid is unsure).
        if kind == .zoom, m.decks[deck].gridDynamic, let e = m.engineForGrid {
            let span = PerformWaveZoom.seconds
            e.gridBeats(deck: deck, from: m.playhead[deck] - span, to: m.playhead[deck] + span, into: &beatBuf)
            inp.beats = beatBuf
        }
        if kind == .zoom { inp.accents = PerformAccentStore.shared.ticks(uid: m.trackIDs[deck]) }   // [accents] nil unless toggled on
        return inp
    }

    /// Everything that changes the picture; equal → skip the frame.
    private func signature(_ m: PerformModel) -> [Double] {
        // [vocals] the regions' generation (toggle, loads); a deck whose stems just got ready upgrades its guess
        let vr = VocalRegionStore.shared
        if deck < PerformStemsModel.decks { vr.checkUpgrade(uid: m.trackIDs[deck], stemsReady: PerformStemsModel.shared.deck[deck].ready) }
        let vrGen = Double(vr.gen)
        let d = m.decks[deck]
        let px = Double(bounds.width * scale)
        let ph = m.playhead[deck]
        let q: Double
        switch kind {
        case .zoom: q = (ph / (PerformWaveZoom.seconds / max(px, 1)) * 4).rounded()  // quarter-pixel steps
        case .overview: q = (ph / max(d.duration, 1) * px).rounded()   // drawn on whole pixels: the step that shows
        }
        var s: [Double] = [q, PerformWaveZoom.seconds, px, Double(bounds.height), Double(m.waveGen[deck]), d.duration, d.cuePoint,
                           Double(d.status.rawValue), d.playing ? 1 : 0, d.loopBeats ?? -1, d.bpm ?? 0, hover ? 1 : 0, d.slipPosition ?? -1,
                           m.waveforms[deck] == nil ? 0 : 1, vrGen, Double(PerformWaveRenderer.tablesReady)]
        for i in 0..<8 { s.append(d.hotcues[i] ?? -1) }
        if let l = m.frame?.deck(deck).loop { s.append(l.start); s.append(l.end) }
        if let hoverX { s.append(Double(hoverX)) }   // [swcpu] the hover line follows the pointer over a paused deck too
        if kind == .zoom { s.append(Double(PerformAccentStore.shared.gen)) }   // [accents]
        return s
    }

    nonisolated static func encode(_ r: PerformWaveRenderer, _ inp: WaveInput, _ state: WaveRenderState, cb: MTLCommandBuffer, target: MTLTexture, size: CGSize) {
        let kind = inp.kind, deck = inp.deck
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = target
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].storeAction = .store
        let bg = SIMD4<Float>(hex: kind == .zoom ? PerformColors.lane : PerformColors.bg)
        pass.colorAttachments[0].clearColor = MTLClearColor(red: Double(bg.x), green: Double(bg.y), blue: Double(bg.z), alpha: 1)
        guard let enc = cb.makeRenderCommandEncoder(descriptor: pass) else { return }
        let W = Float(size.width), H = Float(size.height), s = Float(inp.scale)
        let d = inp.d
        let ph = inp.ph
        let dur = max(d.duration, 0.001)

        // Time ↔ x mapping.
        let secPerPx: Double
        let tStart: Double
        switch kind {
        case .zoom:
            secPerPx = inp.zoom / Double(W)
            tStart = ph - Double(W) / 2 * secPerPx
        case .overview:
            secPerPx = dur / Double(W)
            tStart = 0
        }
        // [swcpu] The scrolling lane draws edges between pixels (`aa`: coverage in the shader), so lines move by the exact
        // step of each frame instead of standing still and then jumping a pixel. The overview stands still: whole
        // pixels, sharp.
        let aa = kind == .zoom
        func x(_ t: Double) -> Float { let v = Float((t - tStart) / secPerPx); return aa ? v : v.rounded() }

        var rects = state.rects
        rects.removeAll(keepingCapacity: true)
        func add(_ x0: Float, _ y0: Float, _ x1: Float, _ y1: Float, _ c: SIMD4<Float>, kind: Float = 0, uv: SIMD4<Float> = .zero) {
            guard rects.count < PerformWaveView.maxRects, x1 >= -20, x0 <= W + 20 else { return }
            rects.append(PerformGPURect(SIMD4(x0, y0, x1, y1), c, kind: kind, uv: uv))
        }

        let accent = SIMD4<Float>(hex: PerformColors.deck[max(deck, 0) % PerformColors.deck.count])
        let pad: Float = kind == .zoom ? 0 : 2 * s
        let laneTop = pad, laneH = H - 2 * pad

        // Loop region (under the waveform).
        if let l = inp.loop, d.loaded {
            add(x(l.start), 0, x(l.end), H, accent.alpha(0.16))
            add(x(l.start), 0, x(l.start) + s, H, accent.alpha(0.8))
            add(x(l.end) - s, 0, x(l.end), H, accent.alpha(0.8))
        }
        // Centre axis.
        add(0, laneTop + laneH / 2 - 0.5 * s, W, laneTop + laneH / 2 + 0.5 * s, SIMD4(1, 1, 1, 0.06))
        // [vocals] Vocal regions: a translucent band under the waveform (so beat lines, cues and the playhead stay on
        // top), a strip along the top edge, and edges; dashed strip and edges when guessed from the mix.
        if d.loaded {
            for r in VRLane.rects(inp.vocals, zoom: kind == .zoom, tStart: tStart, secPerPx: secPerPx, width: W, top: laneTop, height: laneH, scale: s)
            where rects.count < PerformWaveView.maxRects - 200 {
                rects.append(r)
            }
        }
        let underCount = rects.count

        // Beat grid (zoomed only; hidden above 200 beats in view).
        if kind == .zoom, d.loaded, let beats = inp.beats {
            // [sync] Dynamic grid: each beat where it is; low-confidence beats greyed.
            if beats.count <= 400 {
                for b in beats where b.time >= 0 && b.time <= dur && rects.count < PerformWaveView.maxRects - 60 {
                    let bx = x(b.time)
                    let a: Float = b.unsure ? 0.35 : 1
                    if b.inBar == 1 {
                        add(bx - 0.5 * s, 0, bx + 0.5 * s, H, SIMD4(1, 1, 1, 0.28 * a))
                    } else {
                        add(bx - 0.5 * s, 0, bx + 0.5 * s, H * 0.14, SIMD4(1, 1, 1, 0.22 * a))
                        add(bx - 0.5 * s, H * 0.86, bx + 0.5 * s, H, SIMD4(1, 1, 1, 0.22 * a))
                    }
                }
            }
        } else if kind == .zoom, d.loaded, let bpm = d.bpm {
            let len = 60 / bpm
            let off = inp.beatOffset
            let tEnd = tStart + Double(W) * secPerPx
            if (tEnd - tStart) / len <= 200 {
                var n = Int(((tStart - off) / len).rounded(.up))
                while true {
                    let t = off + Double(n) * len
                    if t > tEnd || rects.count > PerformWaveView.maxRects - 60 { break }
                    if t >= 0 && t <= dur {
                        let bx = x(t)
                        if n % 4 == 0 {
                            add(bx - 0.5 * s, 0, bx + 0.5 * s, H, SIMD4(1, 1, 1, 0.28))
                        } else {
                            add(bx - 0.5 * s, 0, bx + 0.5 * s, H * 0.14, SIMD4(1, 1, 1, 0.22))
                            add(bx - 0.5 * s, H * 0.86, bx + 0.5 * s, H, SIMD4(1, 1, 1, 0.22))
                        }
                    }
                    n += 1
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

        // Cue point (yellow triangle + line).
        if d.loaded {
            let cx = x(d.cuePoint)
            let tw: Float = (kind == .zoom ? 7 : 5) * s
            let y0: Float = 0
            add(cx - 0.5 * s, 0, cx + 0.5 * s, H, SIMD4<Float>(hex: PerformColors.cue, alpha: 0.55))
            add(cx - tw, y0, cx + tw, y0 + tw * 1.1, SIMD4<Float>(hex: PerformColors.cue), kind: 2)
            if kind == .zoom { add(cx - tw, H - tw * 1.1, cx + tw, H, SIMD4<Float>(hex: PerformColors.cue), kind: 3) }
        }

        // Hot cues: line + numbered flag.
        if d.loaded {
            let fh: Float = (kind == .zoom ? 13 : 10) * s
            let fw: Float = (kind == .zoom ? 12 : 9) * s
            for i in 0..<8 {
                guard let t = d.hotcues[i] else { continue }
                let hx = x(t)
                let c = SIMD4<Float>(hex: PerformColors.pads[i])
                add(hx - 0.5 * s, 0, hx + 0.5 * s, H, c.alpha(0.7))
                let fy: Float = kind == .zoom ? H - fh : H - fh
                add(hx, fy, hx + fw, fy + fh, c)
                add(hx + fw * 0.08, fy + fh * 0.05, hx + fw * 0.92, fy + fh * 0.95, SIMD4<Float>(hex: 0x020814), kind: 1,
                    uv: PerformWaveRenderer.atlasUV(i))
            }
        }

        // [xdjaz] Slip shadow playhead: where the deck lands when the scratch / loop / reverse ends. Dashed violet
        // line, drawn only while it has drifted away from the real playhead.
        if d.loaded, let sp = d.slipPosition, abs(sp - ph) > 0.02 {
            let sx = x(sp)
            let c = SIMD4<Float>(hex: 0xA48BFF)
            let dash: Float = 6 * s
            var y: Float = 0
            while y < H { add(sx - 1 * s, y, sx + 1 * s, min(y + dash, H), c.alpha(0.9)); y += dash * 2 }
            add(sx - 4 * s, 0, sx + 4 * s, 3 * s, c)
        }

        // Playhead.
        let phx: Float = kind == .zoom ? W / 2 : x(ph)
        if d.status != .empty {
            add(phx - 5 * s, 0, phx + 5 * s, H, (kind == .zoom ? SIMD4<Float>(1, 1, 1, 0.10) : accent.alpha(0.18)))
            add(phx - 1 * s, 0, phx + 1 * s, H, kind == .zoom ? SIMD4<Float>(1, 1, 1, 0.95) : accent)
        }
        if inp.hover && kind == .overview, let hx = inp.hoverX {
            add(Float(hx) * s - 0.5 * s, 0, Float(hx) * s + 0.5 * s, H, SIMD4(1, 1, 1, 0.35))
        }

        let rb = state.rectBuffers[state.bufIndex]
        state.bufIndex = (state.bufIndex + 1) % state.rectBuffers.count
        state.rects = rects
        let count = rects.count
        rects.withUnsafeBytes { src in
            rb.contents().copyMemory(from: src.baseAddress!, byteCount: src.count)
        }
        var ru = SIMD4<Float>(W, H, aa ? 1 : 0, 0)

        // Rects under the waveform (loop, axis).
        if underCount > 0 {
            enc.setRenderPipelineState(r.rectPipeline)
            enc.setVertexBytes(&ru, length: MemoryLayout<SIMD4<Float>>.stride, index: 0)
            enc.setVertexBuffer(rb, offset: 0, index: 1)
            enc.setFragmentTexture(r.atlas, index: 0)
            enc.setFragmentSamplerState(r.sampler, index: 0)
            enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: underCount)
        }

        // Waveform columns.
        if let bins = r.binsBuffer(deck: deck, gen: inp.gen, waveform: inp.wave, now: inp.offscreen) {
            let colDur = max(1, (secPerPx * bins.bps).rounded(.up)) / bins.bps
            let first = Int((tStart / colDur).rounded(.down)) - 1
            let cols = Int((Double(W) * secPerPx / colDur).rounded(.up)) + 3
            // x of the first column and the column width are worked out in doubles: seconds in a Float are 0.1 px
            // coarse late in a long track at the closest zoom.
            var u = PerformWaveUniforms(size: SIMD2(W, H), x0: Float((Double(first) * colDur - tStart) / secPerPx), colPx: Float(colDur / secPerPx),
                                 binsPerCol: Int32((colDur * bins.bps).rounded()),
                                 firstCol: Int32(first), cols: Int32(cols), binCount: Int32(bins.count),
                                 playheadX: Float((ph - tStart) / secPerPx), dim: kind == .zoom ? 0.55 : 0.42, gain: kind == .zoom ? 0.96 : 0.92,
                                 top: laneTop, height: laneH)
            enc.setRenderPipelineState(r.wavePipeline)
            enc.setVertexBytes(&u, length: MemoryLayout<PerformWaveUniforms>.stride, index: 0)
            enc.setVertexBuffer(bins.buffer, offset: 0, index: 1)
            enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: cols * 3)
        }

        // Rects over the waveform (grid, markers, playhead).
        if count > underCount {
            enc.setRenderPipelineState(r.rectPipeline)
            enc.setVertexBytes(&ru, length: MemoryLayout<SIMD4<Float>>.stride, index: 0)
            enc.setVertexBuffer(rb, offset: underCount * MemoryLayout<PerformGPURect>.stride, index: 1)
            enc.setFragmentTexture(r.atlas, index: 0)
            enc.setFragmentSamplerState(r.sampler, index: 0)
            enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: count - underCount)
        }
        enc.endEncoding()
    }

    // MARK: snapshot (offscreen)

    override func draw(_ dirtyRect: NSRect) {
        guard offscreen, let r = renderer, let m = model, bounds.width > 1 else { return }
        let size = CGSize(width: bounds.width * scale, height: bounds.height * scale)
        let td = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: PerformWaveRenderer.pixelFormat, width: Int(size.width),
                                                          height: Int(size.height), mipmapped: false)
        td.usage = [.renderTarget, .shaderRead]
        td.storageMode = .shared
        guard let tex = r.device.makeTexture(descriptor: td), let cb = r.queue.makeCommandBuffer() else { return }
        Self.encode(r, input(m), state, cb: cb, target: tex, size: size)
        cb.commit()
        cb.waitUntilCompleted()
        let w = Int(size.width), h = Int(size.height)
        var bytes = [UInt8](repeating: 0, count: w * h * 4)
        tex.getBytes(&bytes, bytesPerRow: w * 4, from: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0)
        let info = CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        guard let provider = CGDataProvider(data: Data(bytes) as CFData),
              let img = CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: info, provider: provider,
                                decode: nil, shouldInterpolate: true, intent: .defaultIntent),
              let ctx = NSGraphicsContext.current?.cgContext else { return }
        ctx.saveGState()
        ctx.translateBy(x: 0, y: bounds.height)
        ctx.scaleBy(x: 1, y: -1)
        ctx.draw(img, in: bounds)
        ctx.restoreGState()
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
            return m.playhead[deck] + Double(px - bounds.width / 2) * PerformWaveZoom.seconds / Double(bounds.width)
        case .overview:
            return Double(px / max(bounds.width, 1)) * d.duration
        }
    }

    /// [swperf] Holding a playing deck's zoomed lane holds the music (`PerformWaveGrab`): from the first drag, or after
    /// `holdDelay` without moving (a quick click still jumps).
    static let holdDelay = 0.15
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
        let t = Timer(timeInterval: Self.holdDelay, repeats: false) { [weak self] _ in MainActor.assumeIsolated { self?.hold(at: p.x) } }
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
        if !dragging && abs(p.x - x0) < 4 { return }
        switch kind {
        case .zoom:
            // Grab the waveform: drag right pulls the music back.
            if grab.deck == nil, m.decks[deck].playing { hold(at: x0) }
            let perPoint = PerformWaveZoom.seconds / Double(max(bounds.width, 1))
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
        let dy = e.hasPreciseScrollingDeltas ? e.scrollingDeltaY / 12 : e.scrollingDeltaY
        guard dy != 0 else { return }
        PerformWaveZoom.zoom(by: pow(1.15, -Double(dy)))
    }

    /// [fourdeck] Trackpad pinch on the zoom lanes: pinch out = zoom in (same 2–64 s clamp).
    override func magnify(with e: NSEvent) {
        model?.wake()   // [uifix] full frame rate while you touch it
        guard kind == .zoom else { super.magnify(with: e); return }
        PerformWaveZoom.zoom(by: 1 / max(1 + Double(e.magnification), 0.2))
    }
}

/// SwiftUI wrapper.
struct PerformWaveLane: NSViewRepresentable {
    let kind: PerformWaveView.Kind
    let deck: Int
    let model: PerformModel
    let help: String

    func makeNSView(context: Context) -> PerformWaveView {
        let v = PerformWaveView(kind: kind, deck: deck)
        v.model = model
        v.toolTip = help
        return v
    }

    func updateNSView(_ v: PerformWaveView, context: Context) {
        v.model = model
        model.setSink(v, suspended: !context.environment.screenActive)   // [perfui] hidden kept-alive screen
        if v.toolTip != help { v.toolTip = help }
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
    /// [vocals] Vocal regions of the deck's track (nil = toggled off / not loaded yet).
    var vocals: [VRBand]? = nil
}

/// Per-view GPU scratch, touched only on the render queue (or synchronously in snapshot mode).
final class WaveRenderState: @unchecked Sendable {
    var rectBuffers: [MTLBuffer] = []
    var bufIndex = 0
    var rects: [PerformGPURect] = []
    let inflight = DispatchSemaphore(value: 2)
    /// [perfwave] This view's render queue (a drawable wait here never holds up another lane).
    let queue = DispatchQueue(label: "perform.waveform", qos: .userInteractive)
    func inflightSignal() { inflight.signal() }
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
