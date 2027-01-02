import AppKit
import QuartzCore
import SummitKit
import SummitUI
import simd

/// What the canvas reports to the map model (main thread).
@MainActor
protocol MapCanvasDelegate: AnyObject {
    func canvasHover(_ i: Int?, at p: CGPoint, option: Bool)
    func canvasClick(_ i: Int?, at p: CGPoint)
    func canvasDoubleClick(_ i: Int?, at p: CGPoint)
    func canvasLasso(_ idxs: [Int], add: Bool)
    func canvasMenu(for i: Int?, label: MapLabelSpec?) -> NSMenu?
    func canvasEscape()
    func canvasNavigate(back: Bool)
    /// Track ids to drag out when a star is held and dragged (the selection if it contains the star).
    func canvasDragIDs(for i: Int) -> [String]
    func canvasTitles(for ids: [String]) -> String
    var lassoTool: Bool { get }
}

/// The map surface: a CAMetalLayer drawn by `MapEngine` on its render thread, plus all pointer / trackpad input.
/// Gestures: drag pans (flick → momentum), two-finger scroll pans, pinch zooms at the pointer, ⌘/⌃-scroll or a mouse
/// wheel zooms, rotate turns (3D), right-drag / ⌥-scroll orbits (3D), ⌃-drag lassos, double-click fits or zooms to a
/// star, smart-zoom (two-finger double-tap) toggles zoom, press-and-hold on a star then drag drags it out.
final class MapCanvasView: NSView, NSDraggingSource {
    let engine: MapEngine
    weak var delegate: MapCanvasDelegate?
    let snapshotMode: Bool
    private var snapshotImage: CGImage?
    private var snapshotPending = false

    private var metalLayer: CAMetalLayer? { layer as? CAMetalLayer }
    private let lassoLayer = CAShapeLayer()

    /// [crashaudit] UI QA: a snapshot-mode app model still gets the live CAMetalLayer canvas (display link and all), so
    /// the stress test drives the real attach / detach path that crashed on switching to Map (release 20).
    nonisolated(unsafe) static var liveLayerInSnapshot = false

    init(engine: MapEngine, snapshot: Bool) {
        self.engine = engine
        self.snapshotMode = snapshot && !Self.liveLayerInSnapshot
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = snapshotMode ? .onSetNeedsDisplay : .never
        lassoLayer.fillColor = NSColor(srgbRed: 1, green: 0.847, blue: 0.302, alpha: 0.07).cgColor
        lassoLayer.strokeColor = NSColor(srgbRed: 1, green: 0.847, blue: 0.302, alpha: 0.95).cgColor
        lassoLayer.lineWidth = 1.5
        lassoLayer.lineDashPattern = [6, 4]
        lassoLayer.lineJoin = .round
        lassoLayer.isHidden = true
        engine.onViewChange = { [weak self] in self?.viewMoved() }
        if snapshotMode {   // async state (neighbour rings, labels) lands after the first render
            Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.refreshSnapshot() } }
        }
    }

    required init?(coder: NSCoder) { fatalError() }

    override func makeBackingLayer() -> CALayer {
        if snapshotMode { return CALayer() }
        let l = CAMetalLayer()
        l.device = engine.device
        l.pixelFormat = MapEngine.pixelFormat
        l.backgroundColor = NSColor(srgbRed: 2 / 255, green: 4 / 255, blue: 10 / 255, alpha: 1).cgColor
        l.needsDisplayOnBoundsChange = false
        l.presentsWithTransaction = false
        l.addSublayer(lassoLayer)
        return l
    }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override var wantsUpdateLayer: Bool { !snapshotMode }

    nonisolated(unsafe) private var occlusionObserver: NSObjectProtocol?

    deinit {
        if let obs = occlusionObserver {
            NotificationCenter.default.removeObserver(obs)
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let obs = occlusionObserver {
            NotificationCenter.default.removeObserver(obs)
            occlusionObserver = nil
        }
        if let w = window {
            MapFrameStats.maxFPSCache = w.screen?.maximumFramesPerSecond ?? NSScreen.main?.maximumFramesPerSecond ?? 60
            updateSize()
            if let l = metalLayer { engine.attach(layer: l) }
            engine.setOccluded(!w.occlusionState.contains(.visible))
            occlusionObserver = NotificationCenter.default.addObserver(
                forName: NSWindow.didChangeOcclusionStateNotification,
                object: w,
                queue: .main
            ) { [weak self] note in
                MainActor.assumeIsolated {
                    guard let self, let win = note.object as? NSWindow else { return }
                    self.engine.setOccluded(!win.occlusionState.contains(.visible))
                }
            }
            installTracking()
        } else {
            engine.detach()
        }
    }

    private var lastBackingKey = ""
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let key = "\(window?.backingScaleFactor ?? 0)|\(window?.colorSpace?.localizedName ?? "")"
        guard key != lastBackingKey else { return }
        lastBackingKey = key
        updateSize()
    }
    override func setFrameSize(_ s: NSSize) { super.setFrameSize(s); updateSize() }

    private func updateSize() {
        let sc = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        let px = MetalDrawableBudget.cappedSize(bounds: bounds.size, scale: sc)
        if let l = metalLayer {
            CATransaction.begin(); CATransaction.setDisableActions(true)
            l.contentsScale = sc
            if l.drawableSize != px { l.drawableSize = px }
            lassoLayer.frame = l.bounds
            CATransaction.commit()
        }
        let effScale = bounds.width > 0 ? px.width / bounds.width : sc
        engine.resize(sizePt: bounds.size, scale: snapshotMode ? snapshotScale : effScale)
        if snapshotMode { refreshSnapshot() }
    }

    var snapshotScale: CGFloat = 2

    // MARK: snapshot mode (cacheDisplay can't capture a CAMetalLayer: render offscreen and draw the image)

    func refreshSnapshot() {
        guard snapshotMode, !snapshotPending else { return }
        snapshotPending = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.snapshotPending = false
            self.snapshotImage = self.engine.renderImage()
            self.needsDisplay = true
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        guard snapshotMode, let ctx = NSGraphicsContext.current?.cgContext else { return }
        if let img = snapshotImage {
            ctx.saveGState()
            ctx.translateBy(x: 0, y: bounds.height); ctx.scaleBy(x: 1, y: -1)   // flipped view
            ctx.interpolationQuality = .high
            ctx.draw(img, in: bounds)
            ctx.restoreGState()
        } else {
            NSColor(srgbRed: 2 / 255, green: 4 / 255, blue: 10 / 255, alpha: 1).setFill()
            bounds.fill()
        }
    }

    // MARK: tracking / hover

    private var tracking: NSTrackingArea?
    private func installTracking() {
        if let t = tracking { removeTrackingArea(t) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect, .cursorUpdate],
                               owner: self, userInfo: nil)
        addTrackingArea(t); tracking = t
    }

    private var lastMouse: CGPoint?
    private var hoverIndex: Int?

    override func mouseMoved(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        lastMouse = p
        updateHover(at: p, option: e.modifierFlags.contains(.option))
    }

    override func mouseExited(with e: NSEvent) {
        lastMouse = nil
        if hoverIndex != nil { hoverIndex = nil; engine.setHover(nil) }
        delegate?.canvasHover(nil, at: .zero, option: false)
        NSCursor.arrow.set()
    }

    override func cursorUpdate(with event: NSEvent) { updateCursor() }

    private func updateHover(at p: CGPoint, option: Bool) {
        let i = engine.pick(p)
        if i != hoverIndex { hoverIndex = i; engine.setHover(i) }
        delegate?.canvasHover(i, at: p, option: option)
        updateCursor()
    }

    private func updateCursor() {
        if gesture != nil { NSCursor.closedHand.set(); return }
        if delegate?.lassoTool == true || NSEvent.modifierFlags.contains(.control) { NSCursor.crosshair.set(); return }
        (hoverIndex != nil ? NSCursor.pointingHand : NSCursor.openHand).set()
    }

    override func flagsChanged(with e: NSEvent) { updateCursor() }

    /// The camera moved under a still pointer: keep the hover honest (cheap: one O(n) pick over cached projections).
    private func viewMoved() {
        guard gesture == nil, let p = lastMouse else { return }
        let i = engine.pick(p)
        if i != hoverIndex { hoverIndex = i; engine.setHover(i); updateCursor() }
        delegate?.canvasHover(i, at: p, option: false)
    }

    // MARK: mouse

    private enum Gesture {
        case pan(start: CGPoint, last: CGPoint, moved: Bool, samples: [(CFTimeInterval, CGFloat, CGFloat)], hit: Int?)
        case orbit(last: CGPoint, start: CGPoint, moved: Bool)
        case lasso(points: [CGPoint])
        case dragOut
    }
    private var gesture: Gesture?
    private var holdTimer: Timer?
    private var holdArmed: Int?

    override func mouseDown(with e: NSEvent) {
        window?.makeFirstResponder(self)
        engine.stopMomentum()
        let p = convert(e.locationInWindow, from: nil)
        if e.modifierFlags.contains(.control) || delegate?.lassoTool == true {
            gesture = .lasso(points: [p])
            return
        }
        let hit = engine.pick(p)
        let orbit = engine.is3D && e.modifierFlags.contains(.shift)
        gesture = orbit ? .orbit(last: p, start: p, moved: false) : .pan(start: p, last: p, moved: false, samples: [], hit: hit)
        holdArmed = nil
        holdTimer?.invalidate()
        if let hit, !orbit {   // press and hold a star → it can be dragged out (to a playlist, a deck)
            holdTimer = Timer.scheduledTimer(withTimeInterval: 0.35, repeats: false) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let self, case .pan(_, _, false, _, _)? = self.gesture else { return }
                    self.holdArmed = hit
                    NSCursor.dragCopy.set()
                }
            }
        }
        updateCursor()
    }

    override func mouseDragged(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        guard let g = gesture else { return }
        switch g {
        case .lasso(var pts):
            pts.append(p)
            gesture = .lasso(points: pts)
            drawLasso(pts)
        case .pan(let start, let last, var moved, var samples, let hit):
            if !moved && hypot(p.x - start.x, p.y - start.y) > 4 {
                moved = true; holdTimer?.invalidate()
                if let armed = holdArmed { startDragOut(armed, event: e); return }
            }
            guard moved else { gesture = .pan(start: start, last: last, moved: false, samples: samples, hit: hit); return }
            let dx = p.x - last.x, dy = p.y - last.y
            if engine.is3D && e.modifierFlags.contains(.shift) {
                engine.orbit(dth: -Float(dx) * 0.006, dph: -Float(dy) * 0.006)
            } else {
                engine.panBy(dx: dx, dy: dy)
            }
            samples.append((CACurrentMediaTime(), dx, dy))
            if samples.count > 6 { samples.removeFirst() }
            gesture = .pan(start: start, last: p, moved: true, samples: samples, hit: hit)
            NSCursor.closedHand.set()
        case .orbit(let last, let start, var moved):
            if !moved && hypot(p.x - start.x, p.y - start.y) > 4 { moved = true }
            if moved { engine.orbit(dth: -Float(p.x - last.x) * 0.006, dph: -Float(p.y - last.y) * 0.006) }
            gesture = .orbit(last: p, start: start, moved: moved)
        case .dragOut:
            break
        }
    }

    override func mouseUp(with e: NSEvent) {
        holdTimer?.invalidate()
        let p = convert(e.locationInWindow, from: nil)
        let g = gesture
        gesture = nil
        holdArmed = nil
        defer { updateCursor() }
        switch g {
        case .lasso(let pts)?:
            lassoLayer.isHidden = true
            lassoLayer.removeAnimation(forKey: "ants")
            if pts.count > 3 {
                let poly = pts.map { SIMD2(Float($0.x), Float($0.y)) }
                delegate?.canvasLasso(MapGeometry.lasso(engine.projected(), poly), add: e.modifierFlags.contains(.shift))
            } else if e.modifierFlags.contains(.control) {
                showMenu(at: p, event: e)   // ⌃-click = context menu (macOS)
            }
        case .pan(_, _, let moved, let samples, _)?:
            if moved {
                let now = CACurrentMediaTime()
                let recent = samples.filter { now - $0.0 < 0.09 }
                if recent.count >= 2 && !(engine.is3D && e.modifierFlags.contains(.shift)) {
                    let span = max(0.016, recent.last!.0 - recent.first!.0)
                    let sx = recent.reduce(0) { $0 + $1.1 }, sy = recent.reduce(0) { $0 + $1.2 }
                    engine.flick(vx: sx / span, vy: sy / span)
                }
                return
            }
            let i = engine.pick(p)
            if e.clickCount >= 2 { delegate?.canvasDoubleClick(i, at: p) } else { delegate?.canvasClick(i, at: p) }
        case .orbit(_, _, let moved)?:
            if !moved {
                let i = engine.pick(p)
                if e.clickCount >= 2 { delegate?.canvasDoubleClick(i, at: p) } else { delegate?.canvasClick(i, at: p) }
            }
        default: break
        }
    }

    private func drawLasso(_ pts: [CGPoint]) {
        let path = CGMutablePath()
        // View points are y-down; if the layer tree renders y-up, flip them.
        let h = bounds.height
        path.addLines(between: lassoLayer.contentsAreFlipped() ? pts : pts.map { CGPoint(x: $0.x, y: h - $0.y) })
        path.closeSubpath()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        lassoLayer.isHidden = false
        if lassoLayer.animation(forKey: "ants") == nil {   // [swshell] only while a lasso is drawn (it ran for ever, hidden)
            let ants = CABasicAnimation(keyPath: "lineDashPhase")
            ants.fromValue = 0; ants.toValue = -20; ants.duration = 0.6; ants.repeatCount = .infinity
            lassoLayer.add(ants, forKey: "ants")
        }
        lassoLayer.path = path
        CATransaction.commit()
    }

    // MARK: right mouse: orbit (3D) or context menu

    private var rightStart: CGPoint?
    private var rightLast: CGPoint?
    private var rightMoved = false

    override func rightMouseDown(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        rightStart = p; rightLast = p; rightMoved = false
        engine.stopMomentum()
    }

    override func rightMouseDragged(with e: NSEvent) {
        guard let s = rightStart, let last = rightLast else { return }
        let p = convert(e.locationInWindow, from: nil)
        if !rightMoved && hypot(p.x - s.x, p.y - s.y) > 4 { rightMoved = true }
        guard rightMoved else { return }
        if engine.is3D { engine.orbit(dth: -Float(p.x - last.x) * 0.006, dph: -Float(p.y - last.y) * 0.006) } else { engine.panBy(dx: p.x - last.x, dy: p.y - last.y) }
        rightLast = p
    }

    override func rightMouseUp(with e: NSEvent) {
        defer { rightStart = nil; rightLast = nil }
        guard !rightMoved else { return }
        showMenu(at: convert(e.locationInWindow, from: nil), event: e)
    }

    override func menu(for event: NSEvent) -> NSMenu? { nil }   // we pop menus ourselves (right-drag orbits)

    private func showMenu(at p: CGPoint, event: NSEvent) {
        let i = engine.pick(p)
        let label = i == nil ? engine.label(at: p) : nil
        guard let menu = delegate?.canvasMenu(for: i, label: label) else { return }
        NSMenu.popUpContextMenu(menu, with: event, for: self)
    }

    // (Mouse buttons 4 / 5 = back / forward: the app's event monitor does it for every screen.)

    // MARK: trackpad / wheel

    override func scrollWheel(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        let m = e.modifierFlags
        if e.hasPreciseScrollingDeltas {
            if m.contains(.command) || m.contains(.control) {
                engine.zoom(by: Float(exp(-Double(e.scrollingDeltaY) * 0.012)), at: p, direct: true)
            } else if engine.is3D && m.contains(.option) {
                engine.orbit(dth: -Float(e.scrollingDeltaX) * 0.006, dph: -Float(e.scrollingDeltaY) * 0.006)
            } else {
                engine.panBy(dx: e.scrollingDeltaX, dy: e.scrollingDeltaY)
            }
        } else {
            // A mouse wheel: zoom at the pointer (eased, so notches glide).
            let dy = e.scrollingDeltaY != 0 ? e.scrollingDeltaY : e.deltaY
            engine.zoom(by: Float(exp(-Double(dy) * 0.12)), at: p, direct: false)
        }
    }

    override func magnify(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        engine.zoom(by: Float(1 / max(0.2, 1 + e.magnification)), at: engine.is3D ? nil : p, direct: true)
    }

    override func rotate(with e: NSEvent) {
        guard engine.is3D else { return }
        engine.orbit(dth: -Float(e.rotation) * .pi / 180, dph: 0)
    }

    override func smartMagnify(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        if engine.zoomLevel > 1.6 { engine.fit() } else { engine.zoom(by: 0.4, at: p, direct: false) }
    }

    // MARK: keyboard

    override func keyDown(with e: NSEvent) {
        let mods = e.modifierFlags.intersection([.command, .control, .option])
        guard mods.isEmpty else { super.keyDown(with: e); return }
        switch e.keyCode {
        case 53: delegate?.canvasEscape()                                     // esc
        case 123: engine.panBy(dx: 80, dy: 0)                                 // ←
        case 124: engine.panBy(dx: -80, dy: 0)                                // →
        case 125: engine.panBy(dx: 0, dy: -80)                                // ↓
        case 126: engine.panBy(dx: 0, dy: 80)                                 // ↑
        default:
            switch e.charactersIgnoringModifiers {
            case "0": engine.fit()
            case "=", "+": engine.zoom(by: 0.7, at: nil, direct: false)
            case "-", "_": engine.zoom(by: 1 / 0.7, at: nil, direct: false)
            default: super.keyDown(with: e)
            }
        }
    }

    // MARK: drag out (hold a star, then drag)

    private func startDragOut(_ i: Int, event: NSEvent) {
        gesture = .dragOut
        guard let delegate else { return }
        let ids = delegate.canvasDragIDs(for: i)
        guard !ids.isEmpty else { return }
        let item = NSDraggingItem(pasteboardWriter: TrackDrag.pasteboardItem(ids: ids, titles: delegate.canvasTitles(for: ids)))
        let p = convert(event.locationInWindow, from: nil)
        item.setDraggingFrame(CGRect(x: p.x - 60, y: p.y - 12, width: 240, height: 24), contents: dragImage(delegate.canvasTitles(for: ids), count: ids.count))
        beginDraggingSession(with: [item], event: event, source: self)
    }

    private func dragImage(_ title: String, count: Int) -> NSImage {
        let text = count > 1 ? "\(count) ♪  \(title)" : "♪  \(title)"
        let font = Typo.nsBody(12, weight: .medium)
        let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.white]
        let s = (text as NSString).size(withAttributes: attrs)
        let size = CGSize(width: min(s.width + 20, 320), height: 24)
        return NSImage(size: size, flipped: false) { r in
            NSTokens.raised.setFill(); NSBezierPath(rect: r).fill()
            NSTokens.sign.setStroke(); NSBezierPath(rect: r.insetBy(dx: 0.5, dy: 0.5)).stroke()
            (text as NSString).draw(in: r.insetBy(dx: 10, dy: 4), withAttributes: attrs)
            return true
        }
    }

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .withinApplication ? [.copy, .generic] : []
    }

    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        gesture = nil
        updateCursor()
    }
}
