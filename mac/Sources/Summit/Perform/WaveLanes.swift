import AppKit
import Metal
import PerformEngine
import QuartzCore
import SummitUI
import SwiftUI

/// [swcpu] All zoomed waveform lanes in one Metal layer: one drawable, one command buffer and one present per frame, for
/// two decks or eight. Each lane had a layer, a drawable, a render queue and a commit of its own, so most of a playing
/// frame's cost was Metal and window-server bookkeeping times the number of decks.
///
/// It lies under the lanes (`PKZoomLane`: letter, messages, drop target, and the `PerformWaveView` that takes the mouse),
/// spans them, and fills the hairline gaps with the window's background. While a deck plays the waveform clock draws it
/// off the main thread; otherwise the frame loop draws it here, only when something changed.
@MainActor
final class PerformWaveLanesView: NSView, PerformFrameSink {
    weak var model: PerformModel?

    private let renderer = PerformWaveRenderer.shared
    private var metalLayer: CAMetalLayer?
    nonisolated private let state: WaveRenderState?
    private let offscreen = PerformModel.isSnapshot

    private struct Slot {
        var view: PerformWaveView
        var y: CGFloat, height: CGFloat
        var shown: PerformWaveView.LaneState?
        var ph = Double.nan
        var version: UInt64 = 0
        var input: WaveInput?
        var live = false
        /// [waveread] The lane's brightness now (fades towards `PerformWaveView.brightTarget`); nan = not drawn yet.
        var bright = Float.nan
    }
    private var fadedAt = 0.0
    private var slots: [Slot] = []
    private var versions: UInt64 = 0
    private var dirty = true
    private var postedAt = 0.0
    /// A playing lane's input is made again at least this often: its beats reach one lane width past each side.
    private static let refreshEvery = 0.25
    /// Lane inputs built (tests: a steadily playing deck builds a few a second, not one a frame).
    private(set) var inputsMade = 0

    init(model: PerformModel) {
        self.model = model
        state = renderer.flatMap { WaveRenderState($0.device, lanes: PerformModel.maxDecks, buffers: 3) }
        super.init(frame: .zero)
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
        NoteObservers.of(self).on(PracticeMode.changedNotification, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.redraw() }
        }
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }   // the lanes above take the mouse

    /// The lanes on screen, top to bottom, in this view's coordinates.
    func set(_ lanes: [(view: PerformWaveView, y: CGFloat, height: CGFloat)]) {
        if slots.count == lanes.count, zip(slots, lanes).allSatisfy({ $0.view === $1.view && $0.y == $1.y && $0.height == $1.height }) { return }
        slots = lanes.map { Slot(view: $0.view, y: $0.y, height: $0.height) }
        redraw()
    }

    /// Everything again, now (size, lanes, screen).
    private func redraw() {
        dirty = true
        for i in slots.indices { slots[i].shown = nil }
        if offscreen { needsDisplay = true } else { model.map(render) }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            model?.addSink(self)
            updateScale()
            redraw()
        } else {
            model?.removeSink(self)
            PerformWaveClock.shared.release()   // [wavesmooth]
        }
    }
    private var lastBackingKey = ""
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let key = "\(window?.backingScaleFactor ?? 0)|\(window?.colorSpace?.localizedName ?? "")"
        guard key != lastBackingKey else { return }
        lastBackingKey = key
        updateScale(); redraw()
    }
    override func setFrameSize(_ s: NSSize) {
        let old = frame.size
        super.setFrameSize(s)
        guard s != old else { return }
        updateScale()
        redraw()
    }

    private var scale: CGFloat { window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2 }
    private func updateScale() {
        guard let l = metalLayer else { return }
        l.contentsScale = scale
        let px = MetalDrawableBudget.cappedSize(bounds: bounds.size, scale: scale)
        if l.drawableSize != px { l.drawableSize = px }
    }

    // MARK: per frame

    func render(_ m: PerformModel) {
        if offscreen { needsDisplay = true; return }
        guard let r = renderer, let l = metalLayer, let state, bounds.width > 1, bounds.height > 1, !slots.isEmpty, window != nil else { return }
        let clock = PerformWaveClock.shared
        let clocked = clock.enabled && slots.contains { s in m.frame.map { let f = $0.deck(s.view.deck); return f.isPlaying && !f.scratching } ?? false }
        let changed = update(m, clocked: clocked)
        if clocked, let e = m.engineForGrid {
            if changed { clock.post(view: self, .init(engine: e, layer: l, state: state, lanes: lanes(), size: l.drawableSize)) } else { clock.keepAlive() }
            dirty = true   // the main thread's first frame after this always draws
            return
        }
        clock.release()
        guard changed || dirty else { return }
        let stats = PerformWaveStats.active, trace = PerformWaveTrace.active   // nil in the app
        if state.inflight.wait(timeout: .now()) == .timedOut {
            RuntimeWatchdog.shared.noteWaveInflightSkip()
            stats?.skip()
            dirty = true
            return
        }
        dirty = false
        nonisolated(unsafe) let layer = l
        let all = lanes()
        Self.submit(r, layer: layer, state: state, lanes: all, size: l.drawableSize, target: m.time,
                    raw: trace == nil ? [] : all.map { m.frame?.deck($0.input.deck).position(at: m.time) ?? 0 }, stats: stats, trace: trace)
    }

    /// Brings the lanes' inputs up to date; true if the picture changed (or, with the clock drawing, if it needs new inputs).
    private func update(_ m: PerformModel, clocked: Bool) -> Bool {
        let now = CACurrentMediaTime()
        let refresh = now - postedAt >= Self.refreshEvery
        let step = PerformWaveZoom.seconds / Double(max(bounds.width * scale, 1)) / 4   // a quarter pixel
        var changed = false
        let dt = now - fadedAt
        fadedAt = now
        let heard = PerformWaveLook.liveMask(m)
        for i in slots.indices {
            let v = slots[i].view, d = v.deck, f = m.frame?.deck(d)
            // [waveread] A lane on its way to dimmed or back: a step each frame until it is there (about 150 ms).
            let target = v.brightTarget(m, live: heard), fading = slots[i].bright != target
            if fading { slots[i].bright = PerformWaveLook.step(slots[i].bright, to: target, dt: dt); m.wake() }
            let live = clocked && f.map { $0.isPlaying && !$0.scratching } ?? false
            let now = v.laneState(m), ph = m.playhead[d]
            let same = slots[i].shown == now
            let still = same && abs(ph - slots[i].ph) < step
            let near = abs(ph - (slots[i].input?.ph ?? .nan)) < PerformWaveZoom.seconds / 4   // no jump: the last beats still reach
            if !fading, live ? (same && slots[i].live && near && !refresh) : (still && !slots[i].live) { continue }
            slots[i].live = live
            slots[i].ph = ph
            changed = true
            // Only the playhead moved, and the last beats still reach past both sides: the same input with a new playhead.
            if same, !refresh, near {
                slots[i].input?.ph = ph
            } else {
                slots[i].input = v.input(m)
                inputsMade += 1
            }
            let bright = slots[i].bright
            slots[i].input?.bright = bright
            slots[i].shown = now
            versions += 1
            slots[i].version = versions
        }
        if changed, refresh { postedAt = now }
        return changed
    }

    private func lanes() -> [WaveLane] {
        // Match the capped Metal drawable backing scale so lanes never stretch or clip on 4K/5K/6K displays.
        let effScale: Float
        if let l = metalLayer, bounds.height > 0, l.drawableSize.height > 0 {
            effScale = Float(l.drawableSize.height / bounds.height)
        } else {
            effScale = Float(scale)
        }
        return slots.compactMap { x in
            x.input.map { WaveLane(input: $0, y: Float(x.y) * effScale, height: Float(x.height) * effScale, version: x.version) }
        }
    }

    /// Draw one frame on the render queue (`state.inflight` already taken). Main thread or the waveform clock.
    nonisolated static func submit(_ r: PerformWaveRenderer, layer: CAMetalLayer, state st: WaveRenderState, lanes: [WaveLane], size: CGSize,
                                   target tTarget: Double, raw: [Double], stats: PerformWaveStats?, trace: PerformWaveTrace?) {
        // Never block the main thread: drawing (nextDrawable + encode) happens on the render queue; if it's still
        // busy with earlier frames, the caller skipped this one.
        let queued = stats == nil ? 0 : CACurrentMediaTime()
        nonisolated(unsafe) let layer = layer
        // [crashaudit] No view on the render queue: a strong view there could make it the last owner of this NSView
        // when it leaves the window mid-frame, and NSView must not be deallocated off the main thread.
        st.queue.async {
            let started = stats == nil ? 0 : CACurrentMediaTime()
            let asked = CACurrentMediaTime()
            RuntimeWatchdog.shared.noteWaveDrawablePending(startedAt: asked)
            let drawable = layer.nextDrawable()
            RuntimeWatchdog.shared.clearWaveDrawablePending()
            guard let drawable else {
                RuntimeWatchdog.shared.noteWaveDrawableNil(now: CACurrentMediaTime())
                st.inflight.signal()
                return
            }
            guard let cb = r.queue.makeCommandBuffer() else {
                RuntimeWatchdog.shared.logEvent("wave makeCommandBuffer returned nil")
                st.inflight.signal()
                return
            }
            let got = CACurrentMediaTime()
            RuntimeWatchdog.shared.noteWaveDrawable(waitMs: (got - asked) * 1000, now: got)
            st.waited(got - asked, now: got)
            PerformWaveView.encode(r, lanes, st, cb: cb, target: drawable.texture, size: size)
            if let trace {
                for (l, raw) in zip(lanes, raw) {
                    let rec = PerformWaveTrace.Frame(deck: l.input.deck, target: tTarget, ph: l.input.ph, raw: raw,
                                                     px: l.input.ph / (l.input.zoom / Double(size.width)), presented: 0)
                    drawable.addPresentedHandler { d in trace.add(rec, presented: d.presentedTime) }
                }
            }
            cb.present(drawable)
            if let stats {
                let encoded = CACurrentMediaTime(), bytes = st.uploaded
                cb.addCompletedHandler { _ in
                    stats.add(.init(queued: queued, started: started, drawable: got, encoded: encoded, done: CACurrentMediaTime(), lanes: lanes.count, bytes: bytes))
                    st.inflight.signal()
                }
            } else {
                cb.addCompletedHandler { _ in st.inflight.signal() }
            }
            cb.commit()
        }
    }

    // MARK: snapshot (offscreen)

    /// Snapshot mode and tests: the same picture, drawn right away.
    func pictureNow() -> CGImage? {
        guard let r = renderer, let m = model, bounds.width > 1, bounds.height > 1 else { return nil }
        let w = Int((bounds.width * scale).rounded()), h = Int((bounds.height * scale).rounded())
        let all = slots.map { x -> WaveLane in
            var inp = x.view.input(m)
            inp.offscreen = true
            return WaveLane(input: inp, y: Float(x.y * scale), height: Float(x.height * scale))
        }
        guard !all.isEmpty, let bytes = PerformWaveView.pixels(r, all, width: w, height: h), let p = CGDataProvider(data: bytes as CFData) else { return nil }
        let info = CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        return CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                       bitmapInfo: info, provider: p, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard offscreen, let img = pictureNow(), let ctx = NSGraphicsContext.current?.cgContext else { return }
        ctx.saveGState()
        ctx.translateBy(x: 0, y: bounds.height)
        ctx.scaleBy(x: 1, y: -1)
        ctx.draw(img, in: bounds)
        ctx.restoreGState()
    }
}

/// [swcpu] An overview's layers: the track in its unplayed colours, the played colours over it up to the playhead, the slip
/// shadow, the playhead with its glow, the hover line. Moving the playhead is one small layer change per device pixel
/// (about 12 a second on a 4-minute track), no GPU pass of ours.
@MainActor
final class OverviewLayers {
    let root = CALayer()
    private let base = CALayer(), clip = CALayer(), played = CALayer()
    private let slip = CALayer(), slipDash = CAShapeLayer(), slipCap = CALayer()
    private let glow = CALayer(), line = CALayer(), hover = CALayer()
    private let accent: SIMD4<Float>
    private var size = CGSize.zero, scale: CGFloat = 0
    /// The playhead's pixel (Int.min = nothing drawn yet, -1 = no playhead).
    var phPx = Int.min
    private var slipPx = Int.min, hoverPx = Int.min
    /// Playhead moves committed (tests).
    private(set) var moves = 0
    /// Frames a playing deck's next step waits (0 = none).
    var turn = 0
    private var waited = 0

    init(deck: Int) {
        accent = SIMD4(hex: PerformColors.deck[max(deck, 0) % PerformColors.deck.count])
        let none: [String: any CAAction] = ["position": NSNull(), "bounds": NSNull(), "contents": NSNull(), "hidden": NSNull(), "backgroundColor": NSNull(), "path": NSNull()]
        for l in [root, base, clip, played, slip, slipDash, slipCap, glow, line, hover] { l.actions = none; l.anchorPoint = .zero }
        clip.masksToBounds = true
        clip.addSublayer(played)
        for l in [slipDash, slipCap] { slip.addSublayer(l) }
        for l in [base, clip, slip, glow, line, hover] { root.addSublayer(l) }
        for l in [slip, glow, line, hover] { l.isHidden = true }
    }

    func setColors(_ space: CGColorSpace) {
        func c(_ v: SIMD4<Float>) -> CGColor {
            CGColor(colorSpace: space, components: [CGFloat(v.x), CGFloat(v.y), CGFloat(v.z), CGFloat(v.w)]) ?? CGColor(red: CGFloat(v.x), green: CGFloat(v.y), blue: CGFloat(v.z), alpha: CGFloat(v.w))
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        glow.backgroundColor = c(accent.alpha(0.18))
        line.backgroundColor = c(accent)
        hover.backgroundColor = c(SIMD4(1, 1, 1, 0.35))
        slipDash.fillColor = c(SIMD4(hex: 0xA48BFF, alpha: 0.9))
        slipCap.backgroundColor = c(SIMD4(hex: 0xA48BFF))
        CATransaction.commit()
    }

    func set(_ unplayed: CGImage?, _ playedImage: CGImage?) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        base.contents = unplayed
        played.contents = playedImage
        CATransaction.commit()
    }

    /// Positions in device pixels (nil = not shown); `hover` in points.
    func move(playhead: Double?, slip s: Double?, hover h: CGFloat?, size: CGSize, scale: CGFloat) {
        func px(_ v: Double?) -> Int { v.map { $0.isFinite ? Int(max(min($0, 1e6), -1e6).rounded()) : -1 } ?? -1 }
        let ph = px(playhead), sl = px(s), hv = px(h.map { Double($0 * scale) - Double(scale) / 2 })
        let resized = size != self.size || scale != self.scale
        guard resized || ph != phPx || sl != slipPx || hv != hoverPx else { return }
        // [r36] Decks started together step their playheads in the same frame, which then reached the glass late: a step
        // of a pixel or two while playing waits for the deck's turn (at most five frames, after the times' turns).
        if turn > waited, !resized, sl == slipPx, hv == hoverPx, phPx >= 0, ph >= 0, abs(ph - phPx) <= 2 { waited += 1; return }
        waited = 0
        CATransaction.begin(); CATransaction.setDisableActions(true)
        let H = size.height, s2 = scale
        func rect(_ x0: Int, _ w: CGFloat, _ height: CGFloat) -> CGRect { CGRect(x: CGFloat(x0) / s2, y: 0, width: w, height: height) }
        if resized {
            self.size = size; self.scale = scale
            let all = CGRect(origin: .zero, size: size)
            for l in [base, clip, played] { l.contentsScale = scale; l.frame = all }
            root.frame = all
            let p = CGMutablePath()
            var y: CGFloat = 0
            while y < H { p.addRect(CGRect(x: 3, y: y, width: 2, height: min(6, H - y))); y += 12 }
            slipDash.path = p
            slipCap.frame = CGRect(x: 0, y: 0, width: 8, height: 3)
        }
        if resized || ph != phPx {
            moves += 1
            phPx = ph
            let on = playhead != nil
            glow.isHidden = !on; line.isHidden = !on
            clip.frame = rect(0, on ? CGFloat(max(ph, 0)) / s2 : 0, H)
            if on {
                glow.frame = rect(ph - Int(5 * s2), 10, H)
                line.frame = rect(ph - Int(s2), 2, H)
            }
        }
        if resized || sl != slipPx {
            slipPx = sl
            slip.isHidden = s == nil
            slip.frame = rect(sl - Int(4 * s2), 8, H)
        }
        if resized || hv != hoverPx {
            hoverPx = hv
            hover.isHidden = h == nil
            hover.frame = rect(hv, 1, H)
        }
        root.masksToBounds = true
        CATransaction.commit()
    }
}
