import AppKit
import PerformEngine
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

/// Text that changes every frame (times): an AppKit label set from the display-link callback, only when the string
/// changes, so SwiftUI never re-renders for it. [swcpu] Its picture is `LiveDigits`' (ready-made digits): the text system
/// lays out and draws nothing while the numbers run. It stays a text field for everything else (accessibility reads the
/// text when asked, tests and layout helpers read its font and string).
@MainActor
final class PerformLiveLabel: NSTextField, PerformFrameSink {
    weak var model: PerformModel?
    var provider: ((PerformModel) -> (String, NSColor))?
    private var lastColor: NSColor?

    convenience init(font: NSFont, align: NSTextAlignment) {
        self.init(labelWithString: "")
        self.font = font
        alignment = align
        textColor = NSTokens.text
        lineBreakMode = .byClipping
        setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { model?.addSink(self); model.map(render); restyle() } else { model?.removeSink(self) }
    }

    // [uifix] The SwiftUI side always gives this label a fixed frame. A text field's intrinsic size follows its string,
    // so every new time ("3:24" → "3:23") invalidated it and SwiftUI re-laid out the whole window, many times a second
    // while playing. No intrinsic size: a new string only redraws the label.
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}

    /// [r36] A deck's times: decks started together change them in the same frame (twelve labels with six decks), and that
    /// frame reached the glass late. While the deck plays, a new time waits for its deck's turn, at most two frames.
    var turnOf: Int?
    private var waited = 0
    private func notYet(_ m: PerformModel) -> Bool {
        guard let d = turnOf, d % 3 > waited, m.decks[d].playing else { waited = 0; return false }
        waited += 1
        return true
    }

    func render(_ m: PerformModel) {
        guard let (s, c) = provider?(m) else { return }
        if s != text, !text.isEmpty, notYet(m) { return }
        if c !== lastColor, c != lastColor { textColor = c; lastColor = c; cgColor = nil }
        if s != text { text = s; draw() } else if cgColor == nil { draw() }
    }

    // MARK: picture [swcpu]

    private let digits = LiveDigits()
    private var text = ""
    /// The text color resolved for the current appearance; nil = something the picture depends on changed.
    private var cgColor: CGColor?

    override var stringValue: String {
        get { text }
        set { if newValue != text { text = newValue; draw() } }
    }
    override var font: NSFont? { didSet { if font != oldValue { restyle() } } }
    override var alignment: NSTextAlignment { didSet { if alignment != oldValue { restyle() } } }
    override func accessibilityValue() -> String? { text }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {}
    override func makeBackingLayer() -> CALayer { CALayer() }
    override func setFrameSize(_ s: NSSize) {
        let old = frame.size
        super.setFrameSize(s)
        if s != old { restyle() }
    }
    private var lastBackingKey = ""
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let key = "\(window?.backingScaleFactor ?? 0)|\(window?.colorSpace?.localizedName ?? "")"
        guard key != lastBackingKey else { return }
        lastBackingKey = key
        restyle()
    }
    override func viewDidChangeEffectiveAppearance() { super.viewDidChangeEffectiveAppearance(); restyle() }

    private func restyle() { cgColor = nil; draw() }

    private func draw() {
        guard let font, bounds.width > 0, bounds.height > 0, window != nil else { cgColor = nil; return }
        if !wantsLayer { wantsLayer = true }
        if digits.root.superlayer == nil { layerContentsRedrawPolicy = .never; layer?.addSublayer(digits.root) }
        let space = window?.colorSpace?.cgColorSpace ?? CGColorSpace(name: CGColorSpace.sRGB)!
        let color: CGColor
        if let c = cgColor { color = c } else {
            var c = NSColor.white.cgColor
            effectiveAppearance.performAsCurrentDrawingAppearance { c = (self.textColor ?? .labelColor).cgColor }
            cgColor = c; color = c
        }
        let w = bounds.width, align = alignment
        let st = LiveDigits.Style(font: font, color: color, size: bounds.size, scale: window?.backingScaleFactor ?? 2, place: "\(align.rawValue)")
        digits.show(text, st, space: space, left: { line in
            align == .right ? w - 2 - line : align == .center ? (w - line) / 2 : 2
        }, draw: { s in
            super.stringValue = s
            self.effectiveAppearance.performAsCurrentDrawingAppearance { self.cell?.draw(withFrame: self.bounds, in: self) }
            super.stringValue = ""   // only for this drawing: a screenshot drew it over the digits ("-0:00.0" on the time)
        })
    }
}

struct PerformLiveText: NSViewRepresentable {
    let model: PerformModel
    var size: CGFloat = 12
    var align: NSTextAlignment = .left
    /// [livelayer] The font (default: the system's monospaced digits at `size`, medium).
    var font: NSFont? = nil
    let provider: (PerformModel) -> (String, NSColor)

    func makeNSView(context: Context) -> PerformLiveLabel {
        let l = PerformLiveLabel(font: font ?? .monospacedDigitSystemFont(ofSize: size, weight: .medium), align: align)
        l.model = model
        l.provider = provider
        return l
    }
    func updateNSView(_ l: PerformLiveLabel, context: Context) {
        l.model = model
        l.provider = provider
        model.setSink(l, suspended: !context.environment.screenActive)
        l.render(model)
    }
}

/// Calibrated stereo level meter (dB scale −48…0: green < −6 dBFS, amber −6…−1 dBFS, red ≥ −1 dBFS)
/// with subtle nominal dB reference ticks (−18 / −12 / −6 / 0 dBFS) and a latching CLIP LED (click to clear).
/// Animated per frame with plain CALayers (zero SwiftUI, zero layout while playing).
@MainActor
final class PerformLevelMeterView: NSView, PerformFrameSink {
    enum Source: Equatable {
        case master
        case cue
        case deck(Int)
    }

    weak var model: PerformModel?
    var source: Source = .master {
        didSet {
            if source != oldValue {
                shown = [0, 0]; peakHold = [0, 0]; peakAt = [0, 0]
                clipUntil = 0; clipLit = false
                clipLayer.backgroundColor = Self.clipOffColor
                drawn = [-1, -1, -1, -1]
            }
        }
    }
    /// Convenience alias for callers that set `cue = true`.
    var cue: Bool {
        get { source == .cue }
        set { source = newValue ? .cue : .master }
    }
    /// Show the latching CLIP LED at the top of the meter.
    var showClip = true { didSet { if showClip != oldValue { clipLayer.isHidden = !showClip; needsLayout = true } } }
    /// Show subtle nominal dB reference tick hairlines (−18 / −12 / −6 / 0 dBFS).
    var showTicks = true { didSet { if showTicks != oldValue { for t in ticks { t.isHidden = !showTicks }; needsLayout = true } } }

    static let tickDBs: [Double] = [-18, -12, -6, 0]
    static let clipHeight: CGFloat = 3.5
    static let clipGap: CGFloat = 1.5
    static let clipHoldSeconds = 2.5
    static let fallPerSecond = 2.16

    private static let clipOffColor = NSColor(Tokens.tint(0.10)).cgColor
    private static let clipOnColor = NSColor(Color(hex: 0xFF3B5C)).cgColor

    private let bars = [CAGradientLayer(), CAGradientLayer()]
    private let masks = [CALayer(), CALayer()]
    private let peaks = [CALayer(), CALayer()]
    private let tracks = [CALayer(), CALayer()]
    private let ticks = [CALayer(), CALayer(), CALayer(), CALayer()]
    private let clipLayer = CALayer()

    private var shown: [Double] = [0, 0]
    private var peakHold: [Double] = [0, 0]
    private var peakAt: [Double] = [0, 0]
    private var clipUntil = 0.0
    private var clipLit = false
    private var lastAt = 0.0
    private var barHeight: CGFloat = 0
    /// What the layers show, in device pixels: bar and peak per channel (-1 = redraw). A meter at rest, or moving less
    /// than a pixel, commits nothing.
    private var drawn: [Int] = [-1, -1, -1, -1]
    /// Layer updates made (tests).
    private(set) var draws = 0

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer = CALayer()
        for k in 0..<2 {
            tracks[k].backgroundColor = NSColor(Tokens.tint(0.07)).cgColor
            layer?.addSublayer(tracks[k])
            let g = bars[k]
            // Calibrated DJM-style zones on −48..0 dBFS:
            //   green < −6 dBFS (0..0.875), amber −6..−1 dBFS (0.875..0.979), red ≥ −1 dBFS (0.979..1.0).
            g.colors = [
                NSColor(Color(hex: 0x1BA86C)).cgColor,
                NSColor(Color(hex: 0x35D87B)).cgColor,
                NSColor(Color(hex: 0xF4C22C)).cgColor,
                NSColor(Color(hex: 0xFF9624)).cgColor,
                NSColor(Color(hex: 0xFF3B5C)).cgColor,
                NSColor(Color(hex: 0xFF3B5C)).cgColor,
            ]
            g.locations = [0.0, 0.855, 0.878, 0.962, 0.980, 1.0]
            g.startPoint = CGPoint(x: 0.5, y: 0)
            g.endPoint = CGPoint(x: 0.5, y: 1)
            masks[k].backgroundColor = NSColor.black.cgColor
            g.mask = masks[k]
            layer?.addSublayer(g)
            peaks[k].backgroundColor = NSColor.white.withAlphaComponent(0.9).cgColor
            layer?.addSublayer(peaks[k])
        }
        for (i, t) in ticks.enumerated() {
            let db = Self.tickDBs[i]
            t.backgroundColor = (db >= -6 ? NSColor.white.withAlphaComponent(0.32) : NSColor.white.withAlphaComponent(0.18)).cgColor
            layer?.addSublayer(t)
        }
        clipLayer.backgroundColor = Self.clipOffColor
        clipLayer.cornerRadius = 1
        layer?.addSublayer(clipLayer)
        layerContentsRedrawPolicy = .never
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) {
        if showClip && clipLit {
            clearClip()
        } else {
            super.mouseDown(with: event)
        }
    }

    func clearClip() {
        clipUntil = 0
        guard clipLit else { return }
        clipLit = false
        CATransaction.begin(); CATransaction.setDisableActions(true)
        clipLayer.backgroundColor = Self.clipOffColor
        CATransaction.commit()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { model?.addSink(self) } else { model?.removeSink(self) }
    }

    /// The usable bar height below the latching CLIP indicator.
    static func barHeight(for totalHeight: CGFloat, showClip: Bool) -> CGFloat {
        showClip ? max(totalHeight - clipHeight - clipGap, 1) : max(totalHeight, 1)
    }

    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        let scale = window?.backingScaleFactor ?? 2
        let px = 1.0 / scale
        let gap: CGFloat = bounds.width <= 7.5 ? 1 : 2
        let w = max((bounds.width - gap) / 2, 1)
        let bh = Self.barHeight(for: bounds.height, showClip: showClip)
        barHeight = bh
        for k in 0..<2 {
            let r = CGRect(x: CGFloat(k) * (w + gap), y: 0, width: w, height: bh)
            tracks[k].frame = r
            bars[k].frame = r
        }
        clipLayer.isHidden = !showClip
        if showClip {
            clipLayer.frame = CGRect(x: 0, y: bh + Self.clipGap, width: bounds.width, height: Self.clipHeight)
        }
        for (i, t) in ticks.enumerated() {
            t.isHidden = !showTicks
            if showTicks {
                let f = Self.fracDB(Self.tickDBs[i])
                let y = min(max((CGFloat(f) * bh - px).rounded(.toNearestOrEven), 0), max(bh - px, 0))
                t.frame = CGRect(x: 0, y: y, width: bounds.width, height: px)
            }
        }
        CATransaction.commit()
        drawn = [-1, -1, -1, -1]
        model.map(render)
    }

    static func fracDB(_ db: Double) -> Double {
        min(max((db + 48) / 48, 0), 1)
    }

    static func frac(_ level: Float) -> Double {
        guard level > 0 else { return 0 }
        return fracDB(20 * log10(Double(level)))
    }

    func render(_ m: PerformModel) {
        guard let f = m.frame else { return }
        let lv: (left: Float, right: Float)
        let engineClip: Bool
        switch source {
        case .master:
            lv = f.masterLevel
            engineClip = f.masterClip
        case .cue:
            lv = f.cueLevel
            engineClip = max(lv.left, lv.right) >= 0.999
        case .deck(let d):
            let df = f.deck(d)
            lv = df.level
            engineClip = df.clip
        }
        let now = m.time
        // Fast attack, smooth fall: by the clock, so it falls as fast at 60 Hz as at 120 (it was a step per frame).
        let fall = Self.fallPerSecond * min(max(now - lastAt, 0), 0.25)
        lastAt = now
        if showClip && (engineClip || max(lv.left, lv.right) >= 0.999) {
            clipUntil = max(clipUntil, now + Self.clipHoldSeconds)
        }
        let wantClip = showClip && now < clipUntil
        let clipChanged = wantClip != clipLit

        let h = barHeight > 0 ? barHeight : Self.barHeight(for: bounds.height, showClip: showClip)
        let px = Double(h * (window?.backingScaleFactor ?? 2))
        var next = drawn
        for k in 0..<2 {
            let target = Self.frac(k == 0 ? lv.left : lv.right)
            shown[k] = target >= shown[k] ? target : max(target, shown[k] - fall)
            if shown[k] >= peakHold[k] || now - peakAt[k] > 1.2 { peakHold[k] = shown[k]; peakAt[k] = now }
            next[k] = Int((shown[k] * px).rounded()); next[2 + k] = Int((peakHold[k] * px).rounded())
        }
        guard next != drawn || clipChanged else { return }
        let barsChanged = next != drawn
        drawn = next
        draws += 1
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if barsChanged {
            for k in 0..<2 {
                masks[k].frame = CGRect(x: 0, y: 0, width: bars[k].bounds.width, height: h * shown[k])
                let py = h * peakHold[k]
                peaks[k].frame = CGRect(x: tracks[k].frame.minX, y: max(py - 1, 0), width: tracks[k].frame.width, height: peakHold[k] > 0.01 ? 1.5 : 0)
            }
        }
        if clipChanged {
            clipLit = wantClip
            clipLayer.backgroundColor = wantClip ? Self.clipOnColor : Self.clipOffColor
        }
        CATransaction.commit()
    }
}

struct PerformLevelMeter: NSViewRepresentable {
    let model: PerformModel
    var cue = false
    func makeNSView(context: Context) -> PerformLevelMeterView {
        let v = PerformLevelMeterView(frame: .zero)
        v.model = model
        v.cue = cue
        return v
    }
    func updateNSView(_ v: PerformLevelMeterView, context: Context) {
        v.model = model; v.cue = cue
        model.setSink(v, suspended: !context.environment.screenActive)
    }
}

/// [perfui] The frame driver's host, off while Perform is hidden behind another screen (KeepAlive).
struct PerformActiveDisplayHost: View {
    let model: PerformModel
    @ScreenActive private var active
    var body: some View { PerformDisplayLinkHost(model: model, active: active) }
}

/// Hosts the frame driver: the display link follows the screen this view is on.
struct PerformDisplayLinkHost: NSViewRepresentable {
    let model: PerformModel
    /// [perfui] false while Perform is kept alive behind another screen: no frame driver from here.
    var active = true
    func makeNSView(context: Context) -> HostView { let v = HostView(); v.model = model; v.active = active; return v }
    func updateNSView(_ v: HostView, context: Context) {
        v.model = model
        if v.active != active { v.active = active; v.follow() }
    }
    final class HostView: NSView {
        weak var model: PerformModel?
        var active = true
        private weak var observedWindow: NSWindow?
        deinit {
            NotificationCenter.default.removeObserver(self)
        }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let old = observedWindow {
                NotificationCenter.default.removeObserver(self, name: NSWindow.didChangeOcclusionStateNotification, object: old)
                observedWindow = nil
            }
            if let w = window {
                observedWindow = w
                NotificationCenter.default.addObserver(
                    self,
                    selector: #selector(occlusionChanged),
                    name: NSWindow.didChangeOcclusionStateNotification,
                    object: w
                )
            }
            MainActor.assumeIsolated { follow() }
        }
        @objc private func occlusionChanged() {
            guard let w = window, active, w.occlusionState.contains(.visible),
                  model?.isDrivingVisibly == false else { return }
            follow()
        }
        /// Drive frames while in a window and active; let go (only if we are the driver) otherwise.
        func follow() {
            if window != nil && active {
                if model?.drivingView !== self { model?.attachDisplay(self) }
            } else if model?.drivingView === self {
                model?.detachDisplay()
            }
        }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
}

enum PerformTimeText {
    /// "3:25.4"
    static func precise(_ s: Double) -> String {
        guard s.isFinite else { return "–:––.–" }
        let t = max(s, 0)
        let tenths = (t * 10).rounded(.down).trapFreeInt()   // [crashproof] huge finite values trap Int()
        return String(format: "%d:%02d.%d", tenths / 600, tenths / 10 % 60, tenths % 10)
    }
    static func short(_ s: Double) -> String {
        let t = max(s.isNaN ? 0 : s, 0).trapFreeInt()   // [crashproof] Int(max(NaN, 0)) is Int(NaN): a trap every frame
        return String(format: "%d:%02d", t / 60, t % 60)
    }
}

/// [uifix] A deck's playhead as a thin glowing line over a timeline that spans the whole track, moved per display frame
/// with a CALayer (a FrameSink), so a playing deck never re-lays out the SwiftUI window. Transparent to clicks.
@MainActor
final class PerformPlayheadView: NSView, PerformFrameSink {
    weak var model: PerformModel?
    var deck = 0
    var duration: Double = 1
    var color: NSColor = .white { didSet { line.backgroundColor = color.cgColor; line.shadowColor = color.cgColor } }
    private let line = CALayer()
    private var lastX: CGFloat = .nan

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer = CALayer()
        line.shadowOpacity = 1
        line.shadowRadius = 3
        line.shadowOffset = .zero
        layer?.addSublayer(line)
        layerContentsRedrawPolicy = .never
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { model?.addSink(self); model.map(render) } else { model?.removeSink(self) }
    }

    override func layout() { super.layout(); lastX = .nan; model.map(render) }

    func render(_ m: PerformModel) {
        guard PerformModel.isDeck(deck), duration > 0 else { return }
        let x = (CGFloat(m.playhead[deck] / duration) * bounds.width - 1).rounded(.toNearestOrEven)
        guard x != lastX else { return }
        lastX = x
        CATransaction.begin(); CATransaction.setDisableActions(true)
        line.frame = CGRect(x: x, y: 0, width: 2, height: bounds.height)
        CATransaction.commit()
    }
}

struct PerformPlayheadMarker: NSViewRepresentable {
    let model: PerformModel
    let deck: Int
    let duration: Double
    let color: Color
    func makeNSView(context: Context) -> PerformPlayheadView {
        let v = PerformPlayheadView(frame: .zero)
        v.model = model; v.deck = deck; v.duration = duration; v.color = NSColor(color)
        return v
    }
    func updateNSView(_ v: PerformPlayheadView, context: Context) {
        v.model = model; v.deck = deck; v.duration = duration; v.color = NSColor(color)
        model.setSink(v, suspended: !context.environment.screenActive)
        v.render(model)
    }
}
