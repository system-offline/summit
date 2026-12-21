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
    static func mono(_ size: CGFloat) -> NSFont {
        let k = "mono|\(size)"
        if let f = cache[k] { return f }
        let f: NSFont
        if let base = NSFont(name: "Inter", size: size) {
            let d = base.fontDescriptor.addingAttributes([.featureSettings: [[NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
                                                                              NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector]]])
            f = NSFont(descriptor: d, size: size) ?? base
        } else {
            f = .monospacedDigitSystemFont(ofSize: size, weight: .regular)
        }
        cache[k] = f
        return f
    }
    /// Width of `sample` in `font`, rounded up (a fixed frame for a live readout).
    static func width(_ sample: String, _ font: NSFont) -> CGFloat {
        ceil((sample as NSString).size(withAttributes: [.font: font]).width) + 1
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

/// A fader (SummitUI `Fader`'s look: 2 pt track, value fill, 22×6 cap; horizontal: 6×18 cap) drawn with CALayers by
/// the frame loop. Click or drag puts the cap there (Shift: fine, relative), scroll nudges, double-click resets,
/// hover lights the cap. The value is read untracked (`get`) every frame and redrawn only when it changes.
@MainActor
final class PerformLiveFaderView: PerformLiveView {
    var get: () -> Double = { 0 }
    var set: (Double) -> Void = { _ in }
    var range: ClosedRange<Double> = 0...1
    var defaultValue = 1.0
    var vertical = true
    var color = NSColor.white { didSet { if color != oldValue { drawn = nil } } }
    var label = "" { didSet { setAccessibilityLabel(label) } }

    private let track = CALayer(), fill = CALayer(), cap = CALayer()
    private var drawn: (f: Double, lit: Bool, size: CGSize)?
    private var hover = false { didSet { if hover != oldValue { redraw() } } }
    private var dragging = false
    private var fineFrom: (frac: Double, at: CGPoint)?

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
        let f = frac, lit = hover || dragging, sz = bounds.size
        if let d = drawn, d.f == f, d.lit == lit, d.size == sz { return }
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

    private func fracAt(_ p: CGPoint) -> Double {
        vertical ? 1 - Double(p.y / max(bounds.height, 1)) : Double(p.x / max(bounds.width, 1))
    }

    override func mouseDown(with e: NSEvent) {
        if e.clickCount == 2 { set(defaultValue); fineFrom = nil; redraw(); return }
        dragging = true
        let p = convert(e.locationInWindow, from: nil)
        if e.modifierFlags.contains(.shift) { fineFrom = (frac, p); redraw() } else { fineFrom = nil; set(frac: fracAt(p)) }
    }
    override func mouseDragged(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        if e.modifierFlags.contains(.shift) {
            if fineFrom == nil { fineFrom = (frac, p) }
            guard let s = fineFrom else { return }
            let d = vertical ? -Double(p.y - s.at.y) / Double(max(bounds.height, 1)) : Double(p.x - s.at.x) / Double(max(bounds.width, 1))
            set(frac: s.frac + d * 0.2)
        } else {
            fineFrom = nil
            set(frac: fracAt(p))
        }
    }
    override func mouseUp(with e: NSEvent) { dragging = false; fineFrom = nil; redraw() }
    override func scrollWheel(with e: NSEvent) {
        let d = e.hasPreciseScrollingDeltas ? e.scrollingDeltaY : e.scrollingDeltaY * 8
        let fine = e.modifierFlags.contains(.shift) ? 0.2 : 1
        set(frac: frac + Double(e.isDirectionInvertedFromDevice ? -d : d) / 300 * fine)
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
