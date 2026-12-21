import AppKit
import Observation
import SummitUI
import SwiftUI

/// [perfwave] The mixer's knobs and channel faders as display-link sinks (like the waveforms): CALayers redrawn from
/// the frame loop when their value changes, never a SwiftUI update. An EQ / filter / volume sweep from a controller
/// used to re-evaluate a SwiftUI Knob per step and lay out the whole window (30-45 layouts/s while 4 decks swept),
/// and its Canvas waited on RenderBox surfaces. Same look as `Knob` / `Fader` (SummitUI), same gestures: drag
/// (Shift = fine), scroll, double-click resets, hover lights the pointer; same help tip and accessibility value.
struct PerformKnob: View {
    let label: String
    let get: () -> Double
    let set: (Double) -> Void
    var defaultValue = 0.5
    var size: CGFloat = 30
    var color: Color
    var help: String?
    var format: (Double) -> String

    var body: some View {
        VStack(spacing: 3) {
            if !label.isEmpty { Text(label).labelStyle(9, tracking: 1).lineLimit(1).fixedSize(horizontal: true, vertical: false) }
            let w = PerformKnobView.width(size: size, format: format, defaultValue: defaultValue)
            PerformKnobRep(label: label, get: get, set: set, defaultValue: defaultValue, size: size,
                           color: NSColor(color), format: format)
                .frame(width: w, height: size + 3 + PerformKnobView.textH)
        }
        .tip(help ?? (label.isEmpty ? nil : "\(label): drag or scroll; double-click resets"))
    }
}

private struct PerformKnobRep: NSViewRepresentable {
    let label: String
    let get: () -> Double
    let set: (Double) -> Void
    let defaultValue: Double
    let size: CGFloat
    let color: NSColor
    let format: (Double) -> String

    func makeNSView(context: Context) -> PerformKnobView { PerformKnobView() }
    func updateNSView(_ v: PerformKnobView, context: Context) {
        v.configure(label: label, get: get, set: set, defaultValue: defaultValue, size: size, color: color, format: format)
        PerformModel.shared.setSink(v, suspended: !context.environment.screenActive)
    }
}

@MainActor
final class PerformKnobView: NSView, PerformFrameSink {
    static let textH: CGFloat = 13
    static let font: NSFont = {
        let base = NSFont(name: "Inter", size: 10) ?? .systemFont(ofSize: 10)
        let d = base.fontDescriptor.addingAttributes([.featureSettings: [[NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
                                                                          NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector]]])
        return NSFont(descriptor: d, size: 10) ?? base
    }()

    /// As wide as the dial or its widest readout (both ends of the range and the default), whatever the value.
    static func width(size: CGFloat, format: (Double) -> String, defaultValue: Double) -> CGFloat {
        let w = [0.0, 1.0, defaultValue].map { (format($0) as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0
        return max(size, ceil(w))
    }

    private var getter: () -> Double = { 0 }
    private var set: (Double) -> Void = { _ in }
    private var format: (Double) -> String = { String(format: "%.2f", $0) }
    private var defaultValue = 0.5
    private var size: CGFloat = 30
    private var color = NSColor.white
    private var label = ""

    private let track = CAShapeLayer(), arc = CAShapeLayer(), tick = CAShapeLayer(), text = CATextLayer()
    private var drawn: (v: Double, lit: Bool, w: CGFloat, color: NSColor)?
    private var hover = false { didSet { if hover != oldValue { redraw() } } }
    private var dragStart: (frac: Double, y: CGFloat)?

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        for l in [track, arc, tick] {
            l.fillColor = nil
            l.lineCap = .round
            l.actions = ["path": NSNull(), "strokeColor": NSNull()]
            layer?.addSublayer(l)
        }
        track.lineWidth = 2.5; arc.lineWidth = 2.5; tick.lineWidth = 2
        track.strokeColor = NSColor(Tokens.tint(0.12)).cgColor
        text.alignmentMode = .center
        text.actions = ["string": NSNull(), "foregroundColor": NSNull(), "contents": NSNull(), "bounds": NSNull(), "position": NSNull()]
        text.font = Self.font
        text.fontSize = 10
        layer?.addSublayer(text)
        setAccessibilityElement(true)
        setAccessibilityRole(.slider)
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    func configure(label: String, get: @escaping () -> Double, set: @escaping (Double) -> Void, defaultValue: Double, size: CGFloat,
                   color: NSColor, format: @escaping (Double) -> String) {
        self.label = label; self.getter = get; self.set = set; self.defaultValue = defaultValue; self.size = size
        self.color = color; self.format = format
        setAccessibilityLabel(label)
        untrackedRedraw()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            PerformModel.shared.addSink(self)
            text.contentsScale = window?.backingScaleFactor ?? 2
            drawn = nil
            untrackedRedraw()
        } else {
            PerformModel.shared.removeSink(self)
        }
    }

    override func layout() { super.layout(); drawn = nil; untrackedRedraw() }

    /// Called from SwiftUI's update (updateNSView) and AppKit layout: read the value in a scope of its own, so the
    /// representable doesn't start observing the knob (that made every sweep step a SwiftUI update + window layout).
    private func untrackedRedraw() { withObservationTracking { redraw() } onChange: {} }

    func render(_ m: PerformModel) { redraw() }

    private var value: Double { self.getter() }
    private var frac: Double { min(max(value, 0), 1) }

    private func redraw() {
        let v = value, lit = hover || dragStart != nil
        if let d = drawn, d.v == v, d.lit == lit, d.w == bounds.width, d.color == color { return }
        drawn = (v, lit, bounds.width, color)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        // Dial: Knob.draw's geometry (y down, 135° start, 270° sweep).
        let c = CGPoint(x: bounds.width / 2, y: size / 2)
        let r = size / 2 - 3
        let start = 135.0 * .pi / 180, sweep = 270.0 * .pi / 180
        func path(_ a: Double, _ b: Double) -> CGPath {
            let p = CGMutablePath()
            p.addArc(center: c, radius: r, startAngle: CGFloat(start + sweep * a), endAngle: CGFloat(start + sweep * b), clockwise: false)
            return p
        }
        track.path = path(0, 1)
        let f = frac, d = min(max(defaultValue, 0), 1)
        arc.path = path(min(f, d), max(f, d))
        arc.strokeColor = color.cgColor
        let ang = CGFloat(start + sweep * f)
        let inner = r * 0.35, outer = r - 4
        let t = CGMutablePath()
        t.move(to: CGPoint(x: c.x + cos(ang) * inner, y: c.y + sin(ang) * inner))
        t.addLine(to: CGPoint(x: c.x + cos(ang) * outer, y: c.y + sin(ang) * outer))
        tick.path = t
        tick.strokeColor = (lit ? NSTokens.hi : NSTokens.tube).cgColor
        let s = format(v)
        text.string = s
        text.foregroundColor = (lit ? NSTokens.hi : NSTokens.muted).cgColor
        text.frame = CGRect(x: 0, y: size + 3, width: bounds.width, height: Self.textH)
        CATransaction.commit()
        setAccessibilityValue(s)
    }

    // MARK: input (Knob's gestures)

    private func setFrac(_ f: Double) { set(min(max(f, 0), 1)); redraw() }

    override func hitTest(_ point: NSPoint) -> NSView? {
        let p = convert(point, from: superview)
        let c = CGPoint(x: bounds.width / 2, y: size / 2)
        return hypot(p.x - c.x, p.y - c.y) <= size / 2 ? self : nil   // the dial only (contentShape(Circle()))
    }

    override func mouseDown(with e: NSEvent) {
        if e.clickCount == 2 { set(defaultValue); dragStart = nil; redraw(); return }
        dragStart = (frac, convert(e.locationInWindow, from: nil).y)
        redraw()
    }
    override func mouseDragged(with e: NSEvent) {
        guard let s = dragStart else { return }
        let fine = e.modifierFlags.contains(.shift) ? 0.2 : 1
        let dy = convert(e.locationInWindow, from: nil).y - s.y   // down = positive (flipped)
        setFrac(s.frac - Double(dy) / 160 * fine)
    }
    override func mouseUp(with e: NSEvent) { dragStart = nil; redraw() }
    override func scrollWheel(with e: NSEvent) {
        let d = e.hasPreciseScrollingDeltas ? e.scrollingDeltaY : e.scrollingDeltaY * 8
        setFrac(frac + Double(e.isDirectionInvertedFromDevice ? -d : d) / 300)
    }

    private var tracking: NSTrackingArea?
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let t = tracking { removeTrackingArea(t) }
        let t = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }

    override func accessibilityPerformIncrement() -> Bool { setFrac(frac + 0.05); return true }
    override func accessibilityPerformDecrement() -> Bool { setFrac(frac - 0.05); return true }
}
