import AppKit
import SummitUI

/// [xdjaz] The X-PAD: press plays the effect, sliding picks the beat (Pitch: how far), letting go stops it, unless it
/// was on before. Always in the strip, under the effect it plays.
@MainActor
final class FXPadView: NSView {
    struct Face: Equatable {
        var labels: [String] = []
        /// The cell the effect stands on.
        var at: Int?
        var on = false
    }
    let u: Int
    var face = Face() { didSet { if face != oldValue { needsDisplay = true; say() } } }
    private(set) var held = false { didSet { needsDisplay = true } }
    private var wasOn = false
    private var cell = -1
    private var hover: Int? { didSet { if hover != oldValue { needsDisplay = true } } }
    private var fx: PerformFXModel { PerformFXModel.shared }

    init(_ u: Int) {
        self.u = u
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        toolTip = PerformFXS.xpadHelp
        setAccessibilityElement(true)
        setAccessibilityRole(.slider)
        setAccessibilityLabel("\(PerformFXS.xpad) \(PerformFXS.unitName(u))")
        setAccessibilityHelp(PerformFXS.xpadHelp)
        uiAnchor("fx.xpad.\(u)")
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    private func say() { setAccessibilityValue(face.at.map { face.labels.indices.contains($0) ? face.labels[$0] : "" }) }

    override func draw(_ dirty: NSRect) {
        let n = face.labels.count
        guard n > 0 else { return }
        let b = bounds, w = b.width / CGFloat(n)
        NSGraphicsContext.saveGraphicsState()
        let box = NSBezierPath(roundedRect: b.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius, yRadius: Tokens.radius)
        box.addClip()
        for (i, s) in face.labels.enumerated() {
            let x0 = (CGFloat(i) * w).rounded(), r = CGRect(x: x0, y: 0, width: (CGFloat(i + 1) * w).rounded() - x0, height: b.height)
            let here = i == face.at
            if here {
                NSTokens.sign.withAlphaComponent(held ? 0.6 : face.on ? 0.4 : 0.16).setFill(); r.fill()
            } else if hover == i {
                NSColor(Tokens.tint(0.06)).setFill(); r.fill()
            }
            if i > 0 { NSColor(PerformDeckInk.railDivider).setFill(); CGRect(x: x0, y: 0, width: 1, height: b.height).fill() }
        }
        // Every cell's name when they fit, else every second or third, and always the one it stands on.
        func text(_ i: Int, _ here: Bool) -> NSAttributedString {
            NSAttributedString(string: face.labels[i], attributes: [.font: LiveFont.mono(9), .foregroundColor: here ? NSTokens.hi : NSTokens.muted])
        }
        let widest = face.labels.indices.map { text($0, false).size().width }.max() ?? 0
        let every = max(Int(((widest + 2) / w).rounded(.up)), 1), main = face.at ?? hover
        func place(_ i: Int, _ z: CGSize) -> CGRect {
            CGRect(x: min(max((CGFloat(i) + 0.5) * w - z.width / 2, 2), b.width - z.width - 2), y: ((b.height - z.height) / 2).rounded(), width: z.width, height: z.height)
        }
        let taken = main.map { place($0, text($0, true).size()).insetBy(dx: -3, dy: 0) }
        for i in face.labels.indices where i == main || i % every == 0 {
            let t = text(i, i == face.at), r = place(i, t.size())
            if i != main, let taken, taken.intersects(r) { continue }
            t.draw(at: r.origin)
        }
        NSGraphicsContext.restoreGraphicsState()
        (held ? NSTokens.sign : NSColor(PerformDeckInk.railBorder)).setStroke()
        box.lineWidth = 1
        box.stroke()
    }

    // MARK: playing it

    private func index(_ e: NSEvent) -> Int {
        let n = face.labels.count, x = convert(e.locationInWindow, from: nil).x
        return min(max(Int(x / max(bounds.width, 1) * CGFloat(n)), 0), n - 1)
    }

    /// The press keeps the mouse until the button comes up, wherever the hand goes (as the knobs do): the effect can
    /// neither drop out half-way nor stay on because the release went to something else.
    override func mouseDown(with e: NSEvent) {
        press(e)
        guard let w = window, PerformKnobView.buttonDown() else { return }
        while held {
            guard let n = w.nextEvent(matching: [.leftMouseDragged, .leftMouseUp], until: Date(timeIntervalSinceNow: 0.25),
                                      inMode: .eventTracking, dequeue: true) else {
                if !PerformKnobView.buttonDown() { letGo() }
                continue
            }
            if n.type == .leftMouseUp { letGo() } else { slide(n) }
        }
    }
    override func mouseDragged(with e: NSEvent) { slide(e) }
    override func mouseUp(with e: NSEvent) { letGo() }

    private func press(_ e: NSEvent) {
        guard !held, !face.labels.isEmpty else { return }
        held = true
        cell = -1
        wasOn = fx.fresh(u).on
        slide(e)
        if !wasOn { fx.setOn(u, true) }
    }
    private func slide(_ e: NSEvent) {
        guard held else { return }
        let i = index(e)
        guard i != cell else { return }
        cell = i
        face.at = i
        fx.padTo(u, i)
    }
    private func letGo() {
        guard held else { return }
        held = false
        if !wasOn { fx.setOn(u, false) }
    }
    override func viewWillMove(toWindow w: NSWindow?) {
        super.viewWillMove(toWindow: w)
        if w == nil { letGo() }
    }

    private var tracking: NSTrackingArea?
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let t = tracking { removeTrackingArea(t) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeInActiveApp, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { hover = face.labels.isEmpty ? nil : index(e) }
    override func mouseMoved(with e: NSEvent) { hover = face.labels.isEmpty ? nil : index(e) }
    override func mouseExited(with e: NSEvent) { hover = nil }

    private func nudge(_ by: Int) -> Bool {
        guard let at = face.at, face.labels.indices.contains(at + by) else { return false }
        fx.padTo(u, at + by)
        return true
    }
    override func accessibilityPerformIncrement() -> Bool { nudge(1) }
    override func accessibilityPerformDecrement() -> Bool { nudge(-1) }
}
