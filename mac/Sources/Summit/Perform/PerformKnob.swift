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
    /// [livelayer] Exactly SummitUI `Knob`'s metrics (its value Text box and baseline) where a live knob replaces one
    /// in a row laid out for it (the mixer's master / phones / cue mix).
    var knobMetrics = false

    /// Before / after screenshots (KnobShots): draw the SwiftUI `Knob` instead.
    nonisolated(unsafe) static var legacy = false

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if Self.legacy {
            Knob(label, value: Binding(get: get, set: set), defaultValue: defaultValue, size: size, color: color, help: help, format: format)
        } else {
            current
        }
    }

    private var current: some View {
        VStack(spacing: 3) {
            if !label.isEmpty { Text(label).labelStyle(9, tracking: 1).lineLimit(1).fixedSize(horizontal: true, vertical: false) }
            let w = PerformKnobView.width(size: size, format: format, defaultValue: defaultValue)
            PerformKnobRep(label: label, get: get, set: set, defaultValue: defaultValue, size: size,
                           color: NSColor(color), format: format, textDY: knobMetrics ? PerformKnobView.knobTextDY : 0)
                .frame(width: w, height: size + 3 + (knobMetrics ? PerformKnobView.knobTextH : PerformKnobView.textH))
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
    var textDY: CGFloat = 0

    func makeNSView(context: Context) -> PerformKnobView { PerformKnobView() }
    func updateNSView(_ v: PerformKnobView, context: Context) {
        v.configure(label: label, get: get, set: set, defaultValue: defaultValue, size: size, color: color, format: format)
        v.textDY = textDY
        PerformModel.shared.setSink(v, suspended: !context.environment.screenActive)
    }
}

@MainActor
final class PerformKnobView: NSView, PerformFrameSink {
    static let textH: CGFloat = 13
    /// SwiftUI `Text` in `Typo.mono(10)`: its box (measured) and how much higher it
    /// draws its glyphs than an NSTextField in the same box.
    static var knobTextH: CGFloat { LiveFont.textHeight(10) }
    static let knobTextDY: CGFloat = -1.5
    /// Something else the readout shows (the automatic gain): a change of it draws again.
    var extra: () -> Double = { 0 }
    /// The readout beside the dial (lower half) instead of under it, for a row that is only as high as the dial.
    var beside = false { didSet { if beside != oldValue { text.alignment = beside ? .left : .center; drawn = nil; redraw() } } }
    var textDY: CGFloat = 0 { didSet { if textDY != oldValue { drawn = nil; redraw() } } }
    /// `Typo.mono(10)`: Inter with monospaced digits, or (like SwiftUI) the system font when Inter isn't installed.
    static let font: NSFont = Typo.nsMono(10)

    /// As wide as the dial or its readout at the default value (what the SwiftUI Knob took at rest), whatever the
    /// value: a wider readout ("−19 dB") is drawn a little smaller instead of widening or wrapping the column.
    static func width(size: CGFloat, format: (Double) -> String, defaultValue: Double) -> CGFloat {
        max(size, ceil((format(defaultValue) as NSString).size(withAttributes: [.font: font]).width) + 6)
    }

    /// The readout may run this far past the dial's box on each side: little enough that neighbouring readouts never
    /// touch (7 pt let "+3.8 dB" and "−18 dB" run together; 4 pt leaves ≥ 6 pt between the compact mixer's readouts).
    static let overhang: CGFloat = 4
    private static var fonts: [CGFloat: NSFont] = [:]
    static func font(fitting s: String, in width: CGFloat) -> NSFont {
        let w = (s as NSString).size(withAttributes: [.font: font]).width + 5
        guard w > width else { return font }
        let pt = max(8, (10 * width / w * 2).rounded(.down) / 2)
        if let f = fonts[pt] { return f }
        let f = NSFont(descriptor: font.fontDescriptor, size: pt) ?? font
        fonts[pt] = f
        return f
    }

    private var getter: () -> Double = { 0 }
    private var set: (Double) -> Void = { _ in }
    private var format: (Double) -> String = { String(format: "%.2f", $0) }
    private var defaultValue = 0.5
    /// When a double click goes back to the default.
    var reset = PerformReset.always
    private var size: CGFloat = 30
    private var color = NSColor.white
    private var label = ""

    private let track = CAShapeLayer(), arc = CAShapeLayer(), tick = CAShapeLayer()
    /// The readout: an AppKit label (same text rendering as SwiftUI's; a CATextLayer drew it thinner), no intrinsic size.
    private let text = PerformKnobLabel(labelWithString: "")
    private var drawn: (v: Double, x: Double, lit: Bool, w: CGFloat, color: NSColor)?
    /// [ctlview] Where the controller's own knob stands while it waits to take over: a mark across the dial's rim.
    var hardware: (() -> Double?)?
    private var hwDrawn: Double?
    private lazy var hwMark: CAShapeLayer = {
        let l = CAShapeLayer()
        l.actions = ["path": NSNull(), "hidden": NSNull()]
        l.lineWidth = 2.5; l.lineCap = .round; l.fillColor = nil; l.strokeColor = CtlPickups.color.cgColor
        layer?.addSublayer(l)
        return l
    }()
    private func drawHardware(_ hw: Double?) {
        hwDrawn = hw
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        guard let hw else { hwMark.isHidden = true; return }
        let c = CGPoint(x: beside ? size / 2 : bounds.width / 2, y: size / 2), r = size / 2 - 3
        let a = CGFloat((135 + 270 * hw) * .pi / 180), p = CGMutablePath()
        p.move(to: CGPoint(x: c.x + cos(a) * (r - 3), y: c.y + sin(a) * (r - 3)))
        p.addLine(to: CGPoint(x: c.x + cos(a) * (r + 3), y: c.y + sin(a) * (r + 3)))
        hwMark.path = p
        hwMark.isHidden = false
    }
    private var hover = false { didSet { if hover != oldValue { redraw() } } }
    private var held = false
    private var hand = PerformHand()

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
        text.font = Self.font
        text.alignment = .center
        text.lineBreakMode = .byClipping
        text.textColor = NSTokens.muted
        addSubview(text)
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
            drawn = nil
            untrackedRedraw()
        } else {
            PerformModel.shared.removeSink(self)
        }
    }

    override func layout() { super.layout(); drawn = nil; untrackedRedraw() }

    /// [aklower] New arc colour without re-configuring (FX strip: lit / unlit).
    func setColor(_ c: NSColor) { if c != color { color = c; redraw() } }
    /// [aklower] false: ignores input (the colour FX knobs while colour FX is off).
    var knobEnabled = true

    /// Called from SwiftUI's update (updateNSView) and AppKit layout. A nested `withObservationTracking` does NOT hide
    /// the read from SwiftUI (Observation merges it into the outer scope), so `get` must be an untracked read
    /// (`PerformDecks.Box.peek`): this view polls it every frame anyway.
    private func untrackedRedraw() { redraw() }

    func render(_ m: PerformModel) { redraw() }

    /// In the hand the dial shows the hand's value: the engine reports it a moment later, which made it twitch.
    private var inHand: Double?
    private var value: Double { inHand ?? self.getter() }
    var shownValue: Double { frac }
    var readout: String { text.stringValue }
    var isHeld: Bool { held }
    private var frac: Double { min(max(value, 0), 1) }

    private func redraw() {
        let hw = hardware?()
        if hw != hwDrawn { drawHardware(hw) }
        let v = value, lit = hover || held, x = extra()
        if let d = drawn, d.v == v, d.x == x, d.lit == lit, d.w == bounds.width, d.color == color { return }
        drawn = (v, x, lit, bounds.width, color)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        // Dial: Knob.draw's geometry (y down, 135° start, 270° sweep).
        let c = CGPoint(x: beside ? size / 2 : bounds.width / 2, y: size / 2)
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
        var s = format(v)
        // Too wide even at the smallest size: drop the unit (the HI/MID/LOW label says it's dB) before shrinking more.
        let room = beside ? bounds.width - size - 2 : bounds.width + 2 * Self.overhang
        // (the knob's label says what the number is: dB on HI/MID/LOW, percent on FILTER).
        if (s as NSString).size(withAttributes: [.font: Self.font]).width * 0.8 + 5 > room {
            if s.hasSuffix(" dB") { s = String(s.dropLast(3)) } else if s.hasSuffix("%") { s = String(s.dropLast()) }
        }
        if text.stringValue != s || text.frame.width != bounds.width {
            text.stringValue = s
            let f = Self.font(fitting: s, in: room)
            if text.font != f { text.font = f }
        }
        let tc = lit ? NSTokens.hi : NSTokens.muted
        if text.textColor != tc { text.textColor = tc }
        let tf = beside ? CGRect(x: size + 2, y: size - Self.textH, width: room, height: Self.textH)
            : CGRect(x: -Self.overhang, y: size + 3 + textDY, width: bounds.width + 2 * Self.overhang, height: Self.textH)
        if text.frame != tf { text.frame = tf }
        CATransaction.commit()
        setAccessibilityValue(s)
    }

    // MARK: input (Knob's gestures)

    private func setFrac(_ f: Double) {
        let f = min(max(f, 0), 1)
        if held { inHand = f }
        set(f); redraw()
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard knobEnabled, !isHiddenOrHasHiddenAncestor else { return nil }   // AppKit leaves the hidden check to this method
        return bounds.contains(convert(point, from: superview)) ? self : nil   // the dial and its number: all that lights up under the pointer
    }

    private var reach = PerformReach()
    /// [r37] The press takes the mouse and keeps it until the button comes up (`PerformHold`). The pointer hides and stays on
    /// the knob meanwhile: there is no edge to run into, and the next grab finds the knob under it.
    override func mouseDown(with e: NSEvent) {
        press(e)
        PerformHold.follow(self, lock: true, active: { held }, drag: { drag($0) }, end: { how in
            if how == .cancelled { setFrac(before) }
            letGo()
        })
    }
    override func mouseDragged(with e: NSEvent) { drag(e) }
    override func mouseUp(with e: NSEvent) { letGo() }
    private var before = 0.0

    private func press(_ e: NSEvent) {
        held = true
        inHand = nil
        before = frac
        reach.begin(e)
        hand.begin(frac, at: 0, clicks: e.clickCount, fine: e.modifierFlags.contains(.shift))
        redraw()
    }
    private func drag(_ e: NSEvent) {
        guard held, let f = hand.move(to: reach.travel(e), now: frac, per: 160, fine: e.modifierFlags.contains(.shift)) else { return }
        PerformModel.shared.wake()   // what follows the knob (readouts, meters) at the full rate, with the decks standing too
        setFrac(f)
    }
    private func letGo() {
        guard held else { return }
        held = false
        inHand = nil
        if hand.end(), reset.allows(from: frac, to: defaultValue) { set(defaultValue) }
        redraw()
    }
    override func scrollWheel(with e: NSEvent) {
        let d = e.hasPreciseScrollingDeltas ? e.scrollingDeltaY : e.scrollingDeltaY * 8
        setFrac(scroll.next(from: frac, by: Double(e.isDirectionInvertedFromDevice ? -d : d) / 300))
    }
    private var scroll = PerformScrollTravel()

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

/// [r37] How far a drag has turned a knob, in points: up raises, down lowers. Going clearly sideways counts too (right
/// raises, left lowers), but never against the up-and-down: a hand going up drifts to the side, and that used to cancel out.
struct PerformReach {
    private var last = CGPoint.zero, sum = 0.0
    private var across = 0.0, along = 0.0, sideways = false

    mutating func begin(_ e: NSEvent) { self = PerformReach(); last = e.locationInWindow }
    mutating func travel(_ e: NSEvent) -> Double {
        let p = e.locationInWindow
        var dx = Double(p.x - last.x), dy = Double(p.y - last.y)   // (y up)
        last = p
        if e.type == .leftMouseDragged {   // the pointer stands (held in place, or at the screen's edge), the hand goes on
            if dx == 0 { dx = Double(e.deltaX) }
            if dy == 0 { dy = -Double(e.deltaY) }
        }
        across = across * 0.8 + abs(dx); along = along * 0.8 + abs(dy)
        sideways = across > (sideways ? 1.5 : 3) * along   // (going over takes more than staying: no flutter in between)
        sum += sideways ? dx : dy
        return sum
    }
}

/// [r37] A hand on a knob: the value moves with it from where it was, never jumping at the press. A double click
/// (two presses without moving) resets on its release; letting go and grabbing again quickly is a drag, not a reset (both
/// came with a click count of 2, and the second drag used to throw the control to its default and then do nothing).
struct PerformHand {
    private var from = 0.0, at = 0.0, start = 0.0
    private var fine = false, moved = false, double = false, wasClick = false, placed = false
    static let slop = 3.0

    /// `placed`: this press put the cap where the pointer is, so it isn't the first half of a reset.
    mutating func begin(_ frac: Double, at p: Double, clicks: Int, fine f: Bool, placed: Bool = false) {
        double = clicks == 2 && wasClick
        self.placed = placed
        from = frac; at = p; start = p; fine = f; moved = false
    }
    /// The new value, or nil: nothing to do (a double click's small shake).
    mutating func move(to p: Double, now: Double, per length: Double, fine f: Bool) -> Double? {
        if abs(p - start) >= Self.slop { if double, !moved { at = p; from = now }; moved = true }
        if double, !moved { return nil }
        if f != fine { fine = f; from = now; at = p; return nil }   // Shift pressed or let go: on from here
        return min(max(from + (p - at) / length * (f ? 0.2 : 1), 0), 1)
    }
    /// True: a double click ended (reset).
    mutating func end() -> Bool {
        defer { wasClick = !moved && !double && !placed; double = false }
        return double && !moved
    }
}

/// What a double click on a control may do. A stray one must never make anything loud.
enum PerformReset {
    /// To its default from anywhere (EQ, filter, tempo).
    case always
    /// A level: only ever down to its default, never up.
    case lowersOnly
    /// The crossfader: to the middle, but not from either end (that would bring the other side in at once).
    case notFromEnds

    /// `f`, `to`: where the control is and its default, 0...1 along its travel.
    func allows(from f: Double, to: Double) -> Bool {
        switch self {
        case .always: return true
        case .lowersOnly: return f > to
        case .notFromEnds: return f > 0.05 && f < 0.95
        }
    }
}

/// [perfwave] A label that never reports an intrinsic size (its string changes per frame while a knob sweeps).
final class PerformKnobLabel: NSTextField {
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
