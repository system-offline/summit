import AppKit
import PerformEngine
import Metal
import QuartzCore
import simd

/// The 3D stage as a self-contained AppKit view: a CAMetalLayer driven by its own display link on the visualizer's
/// render thread. Hostable in any window (main window tab, detached window).
///
/// Zero cost when hidden: with no window, hidden, occluded or without a source the display link is paused and, after
/// detaching / losing the source, the renderer and every GPU buffer are released.
///
/// Input: drag orbits (plan view: pans), two-finger scroll pans, pinch / ⌘-scroll / mouse wheel zooms,
/// right- or ⌥-drag pans, double-click returns to the current preset. Keys: 1 front of house, 2 top, 3 DJ, 4 side,
/// P plan view.
final class VizStageView: NSView {
    private(set) var renderer: VizRenderer?
    private var link: CAMetalDisplayLink?
    private var driver: VizLinkDriver?
    private let offscreen: Bool
    private var snapshotImage: CGImage?
    private var occlusionObserver: Any?

    var source: LightingFrameSource? {
        didSet {
            renderer?.setSource(source)
            if source == nil { teardown() } else { updateRunning() }
            if offscreen { refreshSnapshot() }
        }
    }

    /// Fixed source time for snapshots (nil = live).
    var snapshotTime: CFTimeInterval?
    /// The preset last chosen (double-click returns to it).
    private(set) var preset = VizCameraPose.frontOfHouse
    private(set) var hazeLevel: Float = 1
    /// Called on the main thread when the user changes the camera with keys (so a SwiftUI strip can follow).
    var onPresetKey: ((VizCameraPose) -> Void)?

    private var metalLayer: CAMetalLayer? { layer as? CAMetalLayer }
    private let labelLayer = CALayer()
    private var labelLayers: [CATextLayer] = []
    private var lastLabelPose: VizCameraPose?
    private var labelTimer: Timer?
    private var releaseTimer: Timer?
    /// [uifix] Frames per second at most (nil = the display's rate). The Lighting screen's demo preview runs slowly
    /// while lighting is off: it still moves, at a fraction of the cost.
    var frameRateCap: Float? {
        didSet { if oldValue != frameRateCap { applyFrameRate() } }
    }

    /// [rig] The lights change 44 times a second: 60 frames show every change at half the GPU work of 120. The camera
    /// (a drag, a scroll, a preset flight) gets the display's full rate while it moves.
    nonisolated static func rate(cap: Float?, cameraMoving: Bool) -> CAFrameRateRange {
        if let c = cap { return CAFrameRateRange(minimum: c, maximum: c, preferred: c) }
        return cameraMoving ? CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120) : CAFrameRateRange(minimum: 60, maximum: 60, preferred: 60)
    }
    private(set) var cameraMoving = false
    private var cameraRest: Timer?
    private func applyFrameRate() { link?.preferredFrameRateRange = Self.rate(cap: frameRateCap, cameraMoving: cameraMoving) }

    /// Full rate now, back to 60 one second after the last camera input.
    private func cameraMoved() {
        guard !offscreen else { return }
        if !cameraMoving { cameraMoving = true; applyFrameRate() }
        if let t = cameraRest, t.isValid { t.fireDate = Date(timeIntervalSinceNow: 1); return }
        let t = Timer(timeInterval: 1, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.cameraMoving = false; self?.applyFrameRate() }
        }
        RunLoop.main.add(t, forMode: .common)
        cameraRest = t
    }

    init(source: LightingFrameSource?, offscreen: Bool = false) {
        self.offscreen = offscreen
        self.source = source
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = offscreen ? .onSetNeedsDisplay : .never
        labelLayer.masksToBounds = true
        if !offscreen && !VizRenderer.isWarm { VizRenderer.prewarmInBackground() }   // [aklight] compile before it shows
    }

    required init?(coder: NSCoder) { fatalError() }

    deinit {
        RuntimeWatchdog.shared.noteVizActive(false, id: UInt(bitPattern: ObjectIdentifier(self)))
        link?.invalidate()
        releaseTimer?.invalidate()
        if let o = occlusionObserver { NotificationCenter.default.removeObserver(o) }
    }

    override func makeBackingLayer() -> CALayer {
        if offscreen { return CALayer() }
        let l = CAMetalLayer()
        l.pixelFormat = VizRenderer.outputFormat
        l.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
        l.framebufferOnly = true
        l.isOpaque = true
        l.maximumDrawableCount = 3
        l.backgroundColor = NSColor.black.cgColor
        l.needsDisplayOnBoundsChange = false
        l.presentsWithTransaction = false
        l.addSublayer(labelLayer)
        return l
    }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override var wantsUpdateLayer: Bool { !offscreen }

    // MARK: lifecycle

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let o = occlusionObserver { NotificationCenter.default.removeObserver(o); occlusionObserver = nil }
        if let w = window {
            occlusionObserver = NotificationCenter.default.addObserver(forName: NSWindow.didChangeOcclusionStateNotification,
                                                                       object: w, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.updateRunning() }
            }
            updateSize()
            updateRunning()
        } else {
            teardown()
        }
    }

    override func viewDidHide() { super.viewDidHide(); updateRunning() }
    override func viewDidUnhide() { super.viewDidUnhide(); updateRunning() }
    override func viewDidChangeBackingProperties() { super.viewDidChangeBackingProperties(); updateSize() }
    override func setFrameSize(_ s: NSSize) {
        let old = bounds.size
        super.setFrameSize(s)
        updateSize()
        if (old.width <= 1 || old.height <= 1) != (bounds.width <= 1 || bounds.height <= 1) {
            updateRunning()
        }
    }

    private var isVisibleOnScreen: Bool {
        guard let w = window, !isHiddenOrVeiled, bounds.width > 1, bounds.height > 1 else { return false }
        return offscreen || w.occlusionState.contains(.visible)
    }

    /// [aklight] Waiting for the background pipeline compile (the stage starts when it lands).
    private var warming = false

    private func ensureRenderer() -> VizRenderer? {
        if let r = renderer { return r }
        if !offscreen && !VizRenderer.isWarm {
            if !warming {
                warming = true
                VizRenderer.prewarmInBackground { [weak self] in self?.warming = false; self?.updateRunning() }
            }
            return nil
        }
        guard let r = VizRenderer() else { return nil }
        r.setSource(source)
        r.setCamera(preset, tau: 0)
        r.setHaze(hazeLevel)
        renderer = r
        updateSize()
        return r
    }

    /// Start or pause frames to match visibility; release GPU targets when paused.
    /// Cap live Metal backing pixels (1920x1080 = 2,073,600 px) while preserving aspect ratio
    /// so a 4K external TV does not multiply HDR/bloom GPU & WindowServer IOSurface bandwidth 4x.
    nonisolated static let maxLivePixels = 2_073_600
    nonisolated static func cappedDrawableSize(bounds: CGSize, scale: CGFloat, maxPixels: Int = maxLivePixels) -> CGSize {
        let s = max(scale.isFinite ? scale : 1, 0.5)
        let rawW = max(bounds.width.isFinite ? bounds.width * s : 1, 1)
        let rawH = max(bounds.height.isFinite ? bounds.height * s : 1, 1)
        guard maxPixels > 0, rawW * rawH > Double(maxPixels) else {
            return CGSize(width: max(1, rawW.rounded(.down)), height: max(1, rawH.rounded(.down)))
        }
        let k = sqrt(Double(maxPixels) / (rawW * rawH))
        return CGSize(width: max(1, (rawW * k).rounded(.down)), height: max(1, (rawH * k).rounded(.down)))
    }

    private func updateRunning() {
        guard !offscreen else { return }
        let viewID = UInt(bitPattern: ObjectIdentifier(self))
        let run = source != nil && isVisibleOnScreen
        if run {
            releaseTimer?.invalidate()
            releaseTimer = nil
            guard let r = ensureRenderer(), let l = metalLayer else {
                RuntimeWatchdog.shared.noteVizActive(false, id: viewID)
                return
            }
            l.device = r.device
            if link == nil {
                let dl = CAMetalDisplayLink(metalLayer: l)
                let d = VizLinkDriver(renderer: r, viewID: viewID)
                driver = d
                dl.delegate = d
                dl.preferredFrameRateRange = Self.rate(cap: frameRateCap, cameraMoving: cameraMoving)
                dl.preferredFrameLatency = 2
                dl.add(to: VizRenderThread.shared.runLoop, forMode: .default)
                link = dl
                applyFrameRate()
            }
            link?.isPaused = false
            RuntimeWatchdog.shared.noteVizActive(true, id: viewID)
            startLabels()
        } else {
            RuntimeWatchdog.shared.noteVizActive(false, id: viewID)
            link?.isPaused = true
            renderer?.stats.pause()
            stopLabels()
            // Debounce GPU target release so transient occlusion blips do not flash black or thrash allocations.
            if releaseTimer == nil, renderer != nil {
                let t = Timer(timeInterval: 1.5, repeats: false) { [weak self] _ in
                    MainActor.assumeIsolated {
                        guard let self else { return }
                        self.releaseTimer = nil
                        guard !self.isVisibleOnScreen, let r = self.renderer else { return }
                        VizRenderThread.shared.perform { r.releaseTargets() }
                    }
                }
                RunLoop.main.add(t, forMode: .common)
                releaseTimer = t
            }
        }
    }

    /// Everything off: display link gone, renderer (pipelines, scene, textures) released.
    private func teardown() {
        RuntimeWatchdog.shared.noteVizActive(false, id: UInt(bitPattern: ObjectIdentifier(self)))
        releaseTimer?.invalidate()
        releaseTimer = nil
        link?.invalidate()
        link = nil
        driver = nil
        stopLabels()
        if let r = renderer {
            renderer = nil
            VizRenderThread.shared.perform { r.release() }
        }
    }

    /// UI QA diagnostics: the slowest `updateSize` (ms).
    nonisolated(unsafe) static var updateSizeMaxMs = 0.0
    private func updateSize() {
        let t0 = CACurrentMediaTime()
        defer { Self.updateSizeMaxMs = max(Self.updateSizeMaxMs, (CACurrentMediaTime() - t0) * 1000) }
        let sc = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        let px = offscreen
            ? CGSize(width: max(bounds.width * sc, 1), height: max(bounds.height * sc, 1))
            : Self.cappedDrawableSize(bounds: bounds.size, scale: sc)
        if let l = metalLayer {
            CATransaction.begin(); CATransaction.setDisableActions(true)
            l.contentsScale = sc
            l.drawableSize = px
            labelLayer.frame = l.bounds
            CATransaction.commit()
        }
        renderer?.resize(width: Int(px.width), height: Int(px.height))
        lastLabelPose = nil
        if offscreen { refreshSnapshot() }
    }

    // MARK: camera API

    func setPreset(_ p: VizCameraPose, animated: Bool = true) {
        preset = p
        if animated { cameraMoved() }
        renderer?.setCamera(p, tau: animated ? 0.28 : 0)
        lastLabelPose = nil
        if offscreen { refreshSnapshot() }
    }

    func setHaze(_ h: Float) {
        hazeLevel = h
        renderer?.setHaze(h)
        if offscreen { refreshSnapshot() }
    }


    // MARK: snapshot mode (cacheDisplay can't capture a CAMetalLayer: render offscreen and draw the image)

    var snapshotScale: CGFloat = 2

    /// [aklight] Snapshot mode renders when drawn (the shot's cacheDisplay), not on every change: a stage built
    /// ahead and never shown (Lighting made at idle while another screen is shot) costs no offscreen render (30+ ms),
    /// and several changes in one pass render once.
    private var snapshotStale = false

    /// [rig] Snapshots only: the lights move without telling the view, and a clean layer is not drawn again for the shot
    /// (it showed the first, dark frame). Marked dirty four times a second while shown, as the Map does.
    private var snapshotTimer: Timer?
    private func followSnapshot() {
        guard offscreen, snapshotTimer == nil, source is VizEngineSource else { return }
        snapshotTimer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] t in
            MainActor.assumeIsolated {
                guard let self, self.window != nil else { t.invalidate(); self?.snapshotTimer = nil; return }
                self.refreshSnapshot()
            }
        }
    }

    func refreshSnapshot() {
        guard offscreen, source != nil, bounds.width > 1 else { return }
        followSnapshot()
        snapshotStale = true
        needsDisplay = true
    }

    private func renderSnapshot() {
        snapshotStale = false
        guard let r = ensureRenderer() else { return }
        snapshotImage = r.renderImage(width: Int(bounds.width * snapshotScale), height: Int(bounds.height * snapshotScale),
                                      sourceTime: snapshotTime)
        layoutLabels(force: true)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard offscreen, let ctx = NSGraphicsContext.current?.cgContext else { return }
        if snapshotStale || (snapshotImage == nil && source != nil && bounds.width > 1) { renderSnapshot() }
        if let img = snapshotImage {
            ctx.saveGState()
            ctx.translateBy(x: 0, y: bounds.height); ctx.scaleBy(x: 1, y: -1)
            ctx.interpolationQuality = .high
            ctx.draw(img, in: bounds)
            ctx.restoreGState()
            if let pose = renderer?.lastView.pose, pose.plan > 0.5 { drawLabelsCG(ctx) }
        } else {
            NSColor.black.setFill(); bounds.fill()
        }
    }

    // MARK: plan-view labels (fixture names under their discs)

    private func startLabels() {
        guard labelTimer == nil else { return }
        labelTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.layoutLabels(force: false) }
        }
    }

    private func stopLabels() { labelTimer?.invalidate(); labelTimer = nil }

    private func labelItems() -> [(String, CGPoint)] {
        guard let r = renderer, let (venue, scene) = r.currentScene else { return [] }
        let v = r.lastView
        guard v.pose.plan > 0.5 else { return [] }
        var out: [(String, CGPoint)] = []
        for (i, f) in venue.fixtures.enumerated() where i < scene.footprints.count {
            let fp = scene.footprints[i]
            let p = v.viewProj * SIMD4(fp.0 + SIMD3(0, 0, fp.1 + 0.18), 1)
            guard p.w > 0 else { continue }
            let x = CGFloat((p.x / p.w * 0.5 + 0.5)) * bounds.width
            let y = CGFloat((0.5 - p.y / p.w * 0.5)) * bounds.height
            out.append((Self.shortName(f), CGPoint(x: x, y: y)))
        }
        return out
    }

    static func shortName(_ f: VizFixture) -> String {
        var n = f.name
        for drop in ["Rockwedge LED 54W RGBWA+UV - ", "224LED Bar View ", "224LED Bar "] { n = n.replacingOccurrences(of: drop, with: "") }
        if f.kind == "wedge", let k = Int(n.replacingOccurrences(of: "Rockwedge ", with: "")) { return "W\(k)" }
        return n.replacingOccurrences(of: "Center", with: "Ctr")
    }

    private func layoutLabels(force: Bool) {
        guard let r = renderer else { return }
        let pose = r.lastView.pose
        if !force, pose == lastLabelPose { return }
        lastLabelPose = pose
        let items = labelItems()
        let alpha = Float(max(0, min(1, (pose.plan - 0.6) / 0.4)))
        CATransaction.begin(); CATransaction.setDisableActions(true)
        while labelLayers.count < items.count {
            let t = CATextLayer()
            t.fontSize = 10
            t.font = NSFont.systemFont(ofSize: 10, weight: .medium)
            t.foregroundColor = NSColor(srgbRed: 0.78, green: 0.86, blue: 1, alpha: 0.85).cgColor
            t.alignmentMode = .center
            t.contentsScale = window?.backingScaleFactor ?? 2
            labelLayer.addSublayer(t)
            labelLayers.append(t)
        }
        for (k, t) in labelLayers.enumerated() {
            if k < items.count {
                t.string = items[k].0
                t.frame = CGRect(x: items[k].1.x - 60, y: items[k].1.y, width: 120, height: 14)
                t.opacity = alpha
                t.isHidden = false
            } else {
                t.isHidden = true
            }
        }
        CATransaction.commit()
    }

    private func drawLabelsCG(_ ctx: CGContext) {
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 10, weight: .medium),
            .foregroundColor: NSColor(srgbRed: 0.78, green: 0.86, blue: 1, alpha: 0.85),
        ]
        for (s, p) in labelItems() {
            let a = NSAttributedString(string: s, attributes: attrs)
            let w = a.size().width
            a.draw(at: CGPoint(x: p.x - w / 2, y: p.y))
        }
    }

    // MARK: input

    private var dragMode: Int = 0   // 0 orbit, 1 pan
    private var isPlan: Bool { (renderer?.cameraGoal.plan ?? preset.plan) > 0.5 }

    override func mouseDown(with e: NSEvent) {
        window?.makeFirstResponder(self)
        if e.clickCount == 2 { setPreset(preset); return }
        dragMode = (e.modifierFlags.contains(.option) || e.modifierFlags.contains(.shift) || isPlan) ? 1 : 0
        NSCursor.closedHand.push()
    }

    override func mouseDragged(with e: NSEvent) {
        cameraMoved()
        let dx = Float(e.deltaX), dy = Float(e.deltaY), h = Float(bounds.height)
        if dragMode == 1 {
            renderer?.updateCamera { $0.pan(dx: dx, dy: dy, viewHeight: h) }
        } else {
            renderer?.updateCamera { $0.orbit(dx: dx, dy: dy) }
        }
    }

    override func mouseUp(with e: NSEvent) { NSCursor.pop() }

    override func rightMouseDown(with e: NSEvent) { NSCursor.closedHand.push() }
    override func rightMouseDragged(with e: NSEvent) {
        cameraMoved()
        let dx = Float(e.deltaX), dy = Float(e.deltaY), h = Float(bounds.height)
        renderer?.updateCamera { $0.pan(dx: dx, dy: dy, viewHeight: h) }
    }
    override func rightMouseUp(with e: NSEvent) { NSCursor.pop() }

    override func scrollWheel(with e: NSEvent) {
        cameraMoved()
        if e.hasPreciseScrollingDeltas && !e.modifierFlags.contains(.command) {
            let dx = Float(e.scrollingDeltaX), dy = Float(e.scrollingDeltaY), h = Float(bounds.height)
            if e.modifierFlags.contains(.option) {
                renderer?.updateCamera { $0.orbit(dx: -dx, dy: -dy) }
            } else {
                renderer?.updateCamera { $0.pan(dx: dx, dy: dy, viewHeight: h) }
            }
        } else {
            let d = Float(e.hasPreciseScrollingDeltas ? e.scrollingDeltaY * 0.01 : e.scrollingDeltaY * 0.08)
            renderer?.updateCamera(tau: 0.12) { $0.zoom(exp(-d)) }
        }
    }

    override func magnify(with e: NSEvent) {
        cameraMoved()
        let m = Float(e.magnification)
        renderer?.updateCamera { $0.zoom(exp(-m * 1.4)) }
    }

    override func keyDown(with e: NSEvent) {
        guard e.modifierFlags.intersection([.command, .control, .option]).isEmpty else { super.keyDown(with: e); return }
        let map: [String: VizCameraPose] = ["1": .frontOfHouse, "2": .top, "3": .dj, "4": .side, "p": .planView]
        if let c = e.charactersIgnoringModifiers?.lowercased(), let p = map[c] {
            let target = (c == "p" && preset == .planView) ? VizCameraPose.frontOfHouse : p
            setPreset(target)
            onPresetKey?(target)
        } else {
            super.keyDown(with: e)
        }
    }
}

/// Display-link delegate: runs on the render thread and touches only the (thread-safe) renderer.
final class VizLinkDriver: NSObject, CAMetalDisplayLinkDelegate, @unchecked Sendable {
    let renderer: VizRenderer
    let viewID: UInt
    init(renderer: VizRenderer, viewID: UInt = 0) {
        self.renderer = renderer
        self.viewID = viewID
    }

    func metalDisplayLink(_ link: CAMetalDisplayLink, needsUpdate update: CAMetalDisplayLink.Update) {
        let t0 = CACurrentMediaTime()
        renderer.encode(into: update.drawable.texture, drawable: update.drawable, now: t0)
        let t1 = CACurrentMediaTime()
        RuntimeWatchdog.shared.noteVizFrame(encodeMs: (t1 - t0) * 1000, id: viewID, now: t1)
    }
}

// MARK: - render thread

/// One thread with a run loop for the visualizer's display links (render work stays off the main thread).
final class VizRenderThread: Thread, @unchecked Sendable {
    static let shared: VizRenderThread = {
        let t = VizRenderThread()
        t.name = "summit.viz.render"
        t.qualityOfService = .userInteractive
        t.start()
        t.ready.wait()
        return t
    }()
    private let ready = DispatchSemaphore(value: 0)
    private(set) var runLoop: RunLoop!

    override func main() {
        runLoop = RunLoop.current
        runLoop.add(NSMachPort(), forMode: .default)
        ready.signal()
        while true { autoreleasepool { _ = runLoop.run(mode: .default, before: .distantFuture) } }
    }

    /// Run `f` on the render thread (after any frame being encoded).
    func perform(_ f: @escaping @Sendable () -> Void) {
        runLoop.perform(inModes: [.default], block: f)
        CFRunLoopWakeUp(runLoop.getCFRunLoop())
    }
}
