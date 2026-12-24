import AppKit
import SummitUI

/// [full] The step gate's eight steps, in the X-PAD's place (the gate's beat is picked in the first row): a lit step lets
/// the sound through. Press a step to switch it, slide on to paint the others the same way.
@MainActor
final class FXStepsView: NSView {
    let u: Int
    private var painting: Bool?
    private var fx: PerformFXModel { PerformFXModel.shared }

    init(_ u: Int) {
        self.u = u
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        toolTip = PerformFXS.stepsHelp
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel("\(PerformFXS.steps) \(PerformFXS.unitName(u))")
        setAccessibilityHelp(PerformFXS.stepsHelp)
        uiAnchor("fx.steps.\(u)")
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func draw(_ dirty: NSRect) {
        let b = bounds, w = b.width / 8, bits = fx.steps[u]
        NSGraphicsContext.saveGraphicsState()
        let box = NSBezierPath(roundedRect: b.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius, yRadius: Tokens.radius)
        box.addClip()
        for i in 0..<8 {
            let x0 = (CGFloat(i) * w).rounded(), r = CGRect(x: x0, y: 0, width: (CGFloat(i + 1) * w).rounded() - x0, height: b.height)
            let lit = bits >> i & 1 != 0
            if lit { NSTokens.sign.withAlphaComponent(0.45).setFill(); r.fill() }
            if i > 0 { NSColor(PerformDeckInk.railDivider).setFill(); CGRect(x: x0, y: 0, width: 1, height: b.height).fill() }
            let t = NSAttributedString(string: "\(i + 1)", attributes: [.font: LiveFont.mono(9), .foregroundColor: lit ? NSTokens.hi : NSTokens.muted]), z = t.size()
            t.draw(at: CGPoint(x: r.midX - z.width / 2, y: ((b.height - z.height) / 2).rounded()))
        }
        NSGraphicsContext.restoreGraphicsState()
        NSColor(PerformDeckInk.railBorder).setStroke()
        box.lineWidth = 1
        box.stroke()
    }

    func set(_ bits: Int) { fx.setSteps(u, bits); needsDisplay = true }

    override func mouseDown(with e: NSEvent) {
        painting = nil
        paint(e)
        PerformHold.follow(self, active: { painting != nil }, drag: { paint($0) }, end: { _ in painting = nil })
    }
    override func mouseDragged(with e: NSEvent) { if painting != nil { paint(e) } }
    override func mouseUp(with e: NSEvent) { painting = nil }

    private func paint(_ e: NSEvent) {
        let x = convert(e.locationInWindow, from: nil).x, i = min(max(Int(x / max(bounds.width, 1) * 8), 0), 7), bits = fx.steps[u]
        let on = painting ?? (bits >> i & 1 == 0)
        painting = on
        let next = on ? bits | 1 << i : bits & ~(1 << i)
        if next != bits { set(next) }
    }
}

/// [full] Hold: the reverb's tail hangs as an endless pad, an echo's loop goes round unchanged; let go and it fades.
@MainActor
final class FXFreezeView: NSView {
    let u: Int
    private var held = false { didSet { if held != oldValue { needsDisplay = true; setAccessibilityValue(held ? "on" : "off") } } }
    private static func text(_ hi: Bool) -> NSAttributedString {
        RailText.attr(PerformFXS.freeze, RailText.label(10), hi ? NSTokens.hi : NSTokens.text, tracking: 1)
    }
    var compact = false { didSet { if compact != oldValue { needsDisplay = true } } }
    static var width: CGFloat { (text(true).size().width + 16).rounded(.up) }

    init(_ u: Int) {
        self.u = u
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        toolTip = PerformFXS.freezeHelp
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel("\(PerformFXS.freeze) \(PerformFXS.unitName(u))")
        setAccessibilityHelp(PerformFXS.freezeHelp)
        uiAnchor("fx.freeze.\(u)")
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func draw(_ dirty: NSRect) {
        let box = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius, yRadius: Tokens.radius)
        if held { NSTokens.sign.withAlphaComponent(0.6).setFill(); box.fill() }
        (held ? NSTokens.sign : NSColor(PerformDeckInk.railBorder)).setStroke()
        box.lineWidth = 1
        box.stroke()
        if compact {
            let c = NSImage.SymbolConfiguration(pointSize: 11, weight: .semibold).applying(.init(paletteColors: [held ? NSTokens.hi : NSTokens.text]))
            if let i = NSImage(systemSymbolName: "snowflake", accessibilityDescription: nil)?.withSymbolConfiguration(c) {
                i.draw(in: CGRect(x: (bounds.width - i.size.width) / 2, y: (bounds.height - i.size.height) / 2, width: i.size.width, height: i.size.height),
                       from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            }
            return
        }
        let t = Self.text(held), z = t.size()
        t.draw(at: CGPoint(x: (bounds.width - z.width) / 2, y: ((bounds.height - z.height) / 2).rounded()))
    }

    override func mouseDown(with e: NSEvent) {
        hold(true)
        PerformHold.follow(self, active: { held }, drag: { _ in }, end: { _ in hold(false) })
    }
    override func mouseUp(with e: NSEvent) { hold(false) }
    private func hold(_ on: Bool) {
        guard held != on else { return }
        held = on
        PerformFXModel.shared.freeze(u, on)
    }
    override func viewWillMove(toWindow w: NSWindow?) {
        super.viewWillMove(toWindow: w)
        if w == nil { hold(false) }
    }
    override func viewDidHide() { super.viewDidHide(); hold(false) }
}
