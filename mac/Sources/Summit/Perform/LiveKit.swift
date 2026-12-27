import AppKit
import QuartzCore
import SummitUI
import SwiftUI

// [livelayer] The live-view kit: anything that changes at frame rate is an AppKit leaf drawn by the frame loop
// (PerformModel's display link: a `PerformFrameSink`), never a SwiftUI body. Rules for a live view:
// - fixed size: no intrinsic size (SwiftUI gives it a fixed frame), so a new value never re-lays out the window;
// - values read untracked (`PerformDecks.Box.peek`, `PerformModel.mixerNow`, `@ObservationIgnored` model fields), in
//   `render`, never through SwiftUI;
// - redraw only when what is drawn changed; Core Animation actions off;
// - accessibility value kept current.
// Kit: `PerformLiveView` (base), `PerformLiveText` / `PerformLiveLabel` (LiveViews.swift: text readouts),
// `PerformLiveFader` (faders), `PerformKnob` (knobs), `PerformLevelMeter`, `PerformPlayheadMarker`, `LightRigStrip`.

/// Fonts of the SwiftUI `Typo` styles as NSFonts, for live labels (same rendering as the Text they replace).
@MainActor enum LiveFont {
    private static var cache: [String: NSFont] = [:]
    /// `Typo.mono(size)`: Inter with monospaced digits (the system font's when Inter isn't installed).
    static func mono(_ size: CGFloat) -> NSFont { Typo.nsMono(size) }   // [akplaylists] whole points like SwiftUI
    private static var heights: [CGFloat: CGFloat] = [:]
    /// The height SwiftUI gives `Text(…).font(Typo.mono(size))` (measured once per size): a live readout takes the
    /// same box, so swapping one in moves nothing.
    static func textHeight(_ size: CGFloat) -> CGFloat {
        if let h = heights[size] { return h }
        let h = NSHostingView(rootView: Text("0").font(Typo.mono(size))).fittingSize.height
        heights[size] = h
        return h
    }
    /// Width of `sample` in `font`, rounded up (a fixed frame for a live readout).
    static func width(_ sample: String, _ font: NSFont) -> CGFloat {
        // The widest of the sample's digit patterns ("000.0" … "999.9"): digits needn't all be one width.
        let variants = [sample] + (0...9).map { d in String(sample.map { $0.isNumber ? Character("\(d)") : $0 }) }
        let w = variants.map { ($0 as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0
        return ((w + 2) * 2).rounded(.up) / 2   // + kerning between mixed digits ("120.0" is wider than "000.0" in Inter)
    }
}

/// Base of a live view: layer-backed, no intrinsic size, registered with the frame loop while in a window.
@MainActor
class PerformLiveView: NSView, PerformFrameSink {
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { PerformModel.shared.addSink(self); invalidateDrawn(); render(PerformModel.shared) } else { PerformModel.shared.removeSink(self) }
    }
    override func layout() { super.layout(); invalidateDrawn(); render(PerformModel.shared) }

    /// Forget what was drawn (size or style changed): the next `render` draws.
    func invalidateDrawn() {}
    func render(_ m: PerformModel) {}
}

/// [swperf] Scroll steps on a fader or knob add up over one gesture. Each step used to start from the control's value,
/// and the detent at the centre (pitch, EQ, filter) swallowed every small one: a slow or Shift-fine scroll never left it.
struct PerformScrollTravel {
    private var at = 0.0
    private var last = -1.0
    mutating func next(from now: Double, by d: Double, time: Double = CACurrentMediaTime()) -> Double {
        if time - last > 0.5 || abs(at - now) > 0.03 { at = now }   // a new gesture, or something else moved it
        last = time
        at = min(max(at + d, 0), 1)
        return at
    }
}

/// A fader (SummitUI `Fader`'s look: 2 pt track, value fill, 22×6 cap; horizontal: 6×18 cap) drawn with CALayers by
/// the frame loop. Drag the cap (Shift: fine) or click beside it to put it there, scroll nudges, a double click on the cap resets (`reset`),
/// hover lights the cap. The value is read untracked (`get`) every frame and redrawn only when it changes.
@MainActor
final class PerformLiveFaderView: PerformLiveView {
    var get: () -> Double = { 0 }
    var set: (Double) -> Void = { _ in }
    var range: ClosedRange<Double> = 0...1
    var defaultValue = 1.0
    /// When a double click goes back to the default, and what it does then (nil: sets the default).
    var reset = PerformReset.always
    var onReset: (() -> Void)?
    var vertical = true
    var color = NSColor.white { didSet { if color != oldValue { drawn = nil } } }
    var label = "" { didSet { setAccessibilityLabel(label) } }
    /// [ctlview] Where the controller's own fader stands while it waits to take over (0...1), else nil: drawn hollow, with
    /// a line to the cap (the way it has to go).
    var hardware: (() -> Double?)?
    /// Optional right-click context menu (crossfader / channel fader curves).
    var contextMenu: (() -> NSMenu?)?
    override func menu(for event: NSEvent) -> NSMenu? { contextMenu?() ?? super.menu(for: event) }
    private lazy var ghost: CAShapeLayer = {
        let l = CAShapeLayer()
        l.actions = ["path": NSNull(), "hidden": NSNull()]
        l.fillColor = nil; l.lineWidth = 1.5; l.strokeColor = CtlPickups.color.cgColor
        layer?.addSublayer(l)
        return l
    }()
    private var ghostAt: Double?

    private let track = CALayer(), fill = CALayer(), cap = CALayer()
    private var drawn: (f: Double, lit: Bool, size: CGSize)?
    private var hover = false { didSet { if hover != oldValue { redraw() } } }
    private var dragging = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        for l in [track, fill, cap] { l.actions = ["position": NSNull(), "bounds": NSNull(), "backgroundColor": NSNull()]; layer?.addSublayer(l) }
        track.backgroundColor = NSColor(Tokens.tint(0.1)).cgColor
        layer?.masksToBounds = false
        setAccessibilityElement(true)
        setAccessibilityRole(.slider)
    }
    required init?(coder: NSCoder) { fatalError() }

    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    private var frac: Double {
        let v = get()
        return min(max((v - range.lowerBound) / (range.upperBound - range.lowerBound), 0), 1)
    }
    private func set(frac f: Double) {
        set(range.lowerBound + min(max(f, 0), 1) * (range.upperBound - range.lowerBound))
        redraw()
    }

    override func invalidateDrawn() { drawn = nil }
    override func render(_ m: PerformModel) { redraw() }

    private func redraw() {
        let f = frac, lit = hover || dragging, sz = bounds.size, hw = hardware?()
        if let d = drawn, d.f == f, d.lit == lit, d.size == sz, hw == ghostAt { return }
        if hw != ghostAt || hw != nil { drawGhost(hw, cap: f) }
        drawn = (f, lit, sz)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if vertical {
            let len = sz.height, cx = (sz.width / 2).rounded(.down)
            track.frame = CGRect(x: cx - 1, y: 0, width: 2, height: len)
            fill.frame = CGRect(x: cx - 1, y: len - CGFloat(f) * len, width: 2, height: CGFloat(f) * len)
            let pos = (1 - CGFloat(f)) * len
            cap.frame = CGRect(x: sz.width / 2 - 11, y: pos - 3, width: 22, height: 6)
        } else {
            let len = sz.width, cy = (sz.height / 2).rounded(.down)
            track.frame = CGRect(x: 0, y: cy - 1, width: len, height: 2)
            fill.frame = CGRect(x: 0, y: cy - 1, width: CGFloat(f) * len, height: 2)
            let pos = CGFloat(f) * len
            cap.frame = CGRect(x: pos - 3, y: sz.height / 2 - 9, width: 6, height: 18)
        }
        fill.backgroundColor = color.cgColor
        cap.backgroundColor = (lit ? NSTokens.hi : NSTokens.tube).cgColor
        CATransaction.commit()
        setAccessibilityValue(String(format: "%.0f%%", f * 100))
    }

    /// The controller's fader waits: its place is drawn.
    var waits: Bool { ghostAt != nil }
    private func drawGhost(_ hw: Double?, cap f: Double) {
        ghostAt = hw
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        guard let hw else { ghost.isHidden = true; return }
        let W = bounds.width, H = bounds.height, p = CGMutablePath()
        if vertical {
            let y = (1 - CGFloat(hw)) * H, to = (1 - CGFloat(f)) * H, s: CGFloat = to < y ? -1 : 1, x = W / 2 + 8
            p.addRect(CGRect(x: W / 2 - 11, y: y - 3, width: 22, height: 6))
            if abs(to - y) > 12 {
                let tip = to - s * 5
                p.move(to: CGPoint(x: x, y: y + s * 3)); p.addLine(to: CGPoint(x: x, y: tip))
                p.move(to: CGPoint(x: x - 3, y: tip - s * 4)); p.addLine(to: CGPoint(x: x, y: tip)); p.addLine(to: CGPoint(x: x + 3, y: tip - s * 4))
            }
        } else {
            let x = CGFloat(hw) * W, to = CGFloat(f) * W, s: CGFloat = to < x ? -1 : 1, y = H / 2 - 6
            p.addRect(CGRect(x: x - 3, y: H / 2 - 9, width: 6, height: 18))
            if abs(to - x) > 12 {
                let tip = to - s * 5
                p.move(to: CGPoint(x: x + s * 3, y: y)); p.addLine(to: CGPoint(x: tip, y: y))
                p.move(to: CGPoint(x: tip - s * 4, y: y - 3)); p.addLine(to: CGPoint(x: tip, y: y)); p.addLine(to: CGPoint(x: tip - s * 4, y: y + 3))
            }
        }
        ghost.path = p
        ghost.isHidden = false
    }

    private func fracAt(_ p: CGPoint) -> Double {
        vertical ? 1 - Double(p.y / max(bounds.height, 1)) : Double(p.x / max(bounds.width, 1))
    }

    /// Along the fader, in points: up / right raises.
    private func along(_ e: NSEvent) -> Double { let p = convert(e.locationInWindow, from: nil); return vertical ? -Double(p.y) : Double(p.x) }
    private var length: Double { Double(max(vertical ? bounds.height : bounds.width, 1)) }
    private var hand = PerformHand()
    private var before = 0.0
    /// A press beside the cap puts it there. Off: a press never moves it (the tempo: a stray click threw the deck off beat).
    var jumps = true
    /// How near a press takes the cap as it is, without moving it.
    static let grip = 9.0

    /// [r37] The knobs' way of holding the mouse. Catching the cap never moves it, and letting go and grabbing again
    /// quickly goes on (a click count of 2 used to throw the fader to its default and end the drag).
    override func mouseDown(with e: NSEvent) {
        dragging = true
        before = frac
        let p = convert(e.locationInWindow, from: nil), shift = e.modifierFlags.contains(.shift)
        let place = jumps && !shift && e.clickCount != 2 && abs(fracAt(p) - frac) * length > Self.grip
        if place { set(frac: fracAt(p)) }
        hand.begin(frac, at: along(e), clicks: e.clickCount, fine: shift, placed: place)
        redraw()
        PerformHold.follow(self, active: { dragging }, drag: { mouseDragged(with: $0) }, end: { how in
            if how == .cancelled { set(frac: before) }
            letGo()
        })
    }
    override func mouseDragged(with e: NSEvent) {
        guard dragging, let f = hand.move(to: along(e), now: frac, per: length, fine: e.modifierFlags.contains(.shift)) else { return }
        PerformModel.shared.wake()
        set(frac: f)
    }
    override func mouseUp(with e: NSEvent) { letGo() }
    private func letGo() {
        guard dragging else { return }
        dragging = false
        if hand.end(), reset.allows(from: frac, to: (defaultValue - range.lowerBound) / (range.upperBound - range.lowerBound)) {
            if let onReset { onReset() } else { set(defaultValue) }
        }
        redraw()
    }
    override func scrollWheel(with e: NSEvent) {
        let d = e.hasPreciseScrollingDeltas ? e.scrollingDeltaY : e.scrollingDeltaY * 8
        let fine = e.modifierFlags.contains(.shift) ? 0.2 : 1
        set(frac: scroll.next(from: frac, by: Double(e.isDirectionInvertedFromDevice ? -d : d) / 300 * fine))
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

    override func accessibilityPerformIncrement() -> Bool { set(frac: frac + 0.05); return true }
    override func accessibilityPerformDecrement() -> Bool { set(frac: frac - 0.05); return true }
}

/// SwiftUI face of `PerformLiveFaderView`, sized like `Fader` (26 × length vertical, length × 20 horizontal).
/// `get` must be an untracked read (it is polled every frame).
struct PerformLiveFader: View {
    var label = ""
    let get: () -> Double
    let set: (Double) -> Void
    var range: ClosedRange<Double> = 0...1
    var defaultValue: Double? = nil
    var vertical = true
    var length: CGFloat = 120
    var color: Color = Tokens.sign
    var help: String?

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Rep(label: label, get: get, set: set, range: range, defaultValue: defaultValue ?? range.upperBound, vertical: vertical, color: NSColor(color))
            .frame(width: vertical ? 26 : length, height: vertical ? length : 20)
            .tip(help ?? (label.isEmpty ? nil : "\(label): drag or scroll; double-click resets"))
    }

    private struct Rep: NSViewRepresentable {
        let label: String
        let get: () -> Double
        let set: (Double) -> Void
        let range: ClosedRange<Double>
        let defaultValue: Double
        let vertical: Bool
        let color: NSColor
        func makeNSView(context: Context) -> PerformLiveFaderView { PerformLiveFaderView(frame: .zero) }
        func updateNSView(_ v: PerformLiveFaderView, context: Context) {
            v.get = get; v.set = set; v.range = range; v.defaultValue = defaultValue; v.vertical = vertical; v.color = color
            if v.label != label { v.label = label }
            PerformModel.shared.setSink(v, suspended: !context.environment.screenActive)
            v.invalidateDrawn()
            v.render(PerformModel.shared)
        }
    }
}

/// [livelayer] A text readout that changes at frame rate (BPM, pitch %, a fader's value): `Text(…).font(Typo.mono(size))`
/// as a live label in a fixed frame as wide as `sample` (the widest value it shows) and one line high.
struct PerformLiveReadout: View {
    let model: PerformModel
    var size: CGFloat
    var sample: String
    var align: NSTextAlignment = .right
    let provider: (PerformModel) -> (String, NSColor)

    var body: some View {
        let f = LiveFont.mono(size)
        // Same box and glyph position as the `Text(…).font(Typo.mono(size))` it replaces (before / after crops at
        // 100 %): Text's box (measured); an NSTextField insets its text 2 pt
        // left / right and draws it 2 pt lower, so the label is 4 pt wider than the box (overhanging 2 pt each side,
        // which layout doesn't see) and drawn 2 pt higher.
        PerformLiveText(model: model, size: size, align: align, font: f, provider: provider)
            .frame(width: LiveFont.width(sample, f) + 4)
            .padding(.horizontal, -2)
            .offset(y: -2)
            .frame(width: LiveFont.width(sample, f), height: LiveFont.textHeight(size))
    }
}

/// [livelayer] A native slider (the look of SwiftUI's `Slider` on the Mac: it is an NSSlider) whose value follows the
/// model from the frame loop: `get` is read untracked every frame and the knob moves only when it changed, so a
/// controller sweep never re-evaluates SwiftUI. Double-click resets when `defaultValue` is set.
@MainActor
final class PerformLiveSliderView: NSSlider, PerformFrameSink {
    var get: () -> Double = { 0 }
    var set: (Double) -> Void = { _ in }
    var defaultValue: Double?

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { PerformModel.shared.addSink(self); render(PerformModel.shared) } else { PerformModel.shared.removeSink(self) }
    }
    func render(_ m: PerformModel) {
        let v = get()
        if doubleValue != v, !isTracking { doubleValue = v }
    }
    private var isTracking = false
    override func mouseDown(with e: NSEvent) {
        if e.clickCount == 2, let d = defaultValue { set(d); doubleValue = d; return }
        isTracking = true
        super.mouseDown(with: e)   // tracks until mouse up
        isTracking = false
    }
    @objc func changed(_ s: NSSlider) { set(s.doubleValue) }
}

struct PerformLiveSlider: NSViewRepresentable {
    let get: () -> Double
    let set: (Double) -> Void
    var range: ClosedRange<Double> = 0...1
    var defaultValue: Double? = nil
    var tint: Color
    func makeNSView(context: Context) -> PerformLiveSliderView {
        let s = PerformLiveSliderView()
        s.controlSize = .mini
        s.isContinuous = true
        s.target = s
        s.action = #selector(PerformLiveSliderView.changed(_:))
        s.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return s
    }
    func updateNSView(_ s: PerformLiveSliderView, context: Context) {
        s.get = get; s.set = set; s.defaultValue = defaultValue
        if s.minValue != range.lowerBound { s.minValue = range.lowerBound }
        if s.maxValue != range.upperBound { s.maxValue = range.upperBound }
        let c = NSColor(tint)
        if s.trackFillColor != c { s.trackFillColor = c }
        PerformModel.shared.setSink(s, suspended: !context.environment.screenActive)
        s.render(PerformModel.shared)
    }
}
