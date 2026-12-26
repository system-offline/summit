import AppKit
import QuartzCore
import SummitUI
import SwiftUI

// [akdecks] Deck controls in the Rail style, in AppKit: `PKKey` (PerformDeckButton / PerformDeckKey / PerformLEDKey /
// PerformCueKey), `PKRail` (PerformDeckGroup), `PKPad` (PerformHotCuePad), `PKRangePicker`, `PKSegmented`
// (SummitUI Segmented). Same metrics, colours, states and gestures; each draws itself only when its state changes.

/// The CDJ "waiting" blink of a key: the lit half drawn once into a layer that Core Animation switches on and off
/// at 2 Hz on the wall-clock half second (every blinker blinks together; no work in the app per blink).
@MainActor final class PKBlinkLayer: CALayer {
    private static let all = NSHashTable<PKBlinkLayer>.weakObjects()
    /// Blinking keys in a window (tests: nothing blinks while every deck plays).
    static var live: Int { all.allObjects.filter { !$0.isHidden && $0.superlayer != nil && $0.owner?.window != nil && $0.owner?.isHiddenOrVeiled == false }.count }
    static var blinking: Int { all.allObjects.filter { !$0.isHidden && $0.superlayer != nil && $0.owner?.window != nil && $0.owner?.isHiddenOrVeiled == false && $0.animation(forKey: "blink") != nil }.count }
    weak var owner: NSView?

    override init() {
        super.init()
        actions = ["contents": NSNull(), "bounds": NSNull(), "position": NSNull(), "hidden": NSNull()]
        Self.all.add(self)
    }
    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { fatalError() }

    func start() {
        guard animation(forKey: "blink") == nil else { return }
        let a = CAKeyframeAnimation(keyPath: "opacity")
        a.values = [1, 0]
        a.keyTimes = [0, 0.5, 1]
        a.calculationMode = .discrete
        a.duration = 1
        a.repeatCount = .infinity
        a.isRemovedOnCompletion = false
        a.beginTime = convertTime(CACurrentMediaTime(), from: nil) - Date().timeIntervalSince1970.truncatingRemainder(dividingBy: 1)
        add(a, forKey: "blink")
    }
    func stop() { removeAnimation(forKey: "blink") }
}

/// A deck key. `role` .play (and CUE) = the hero key with an inset LED ring; others are rail segments (in a `PKRail`)
/// or stand-alone outlined keys. A refused key (`reason`) stays hoverable and says why when clicked.
@MainActor class PKKey: PKView {
    struct Face: Hashable {
        var title = ""
        var icon: String?
        var lit = false
        var blink = false
        var role: PerformDeckRole = .plain
        var badge: String?
        var color: NSColor = NSTokens.sign
        var enabled = true
        var width: CGFloat?
        var height: CGFloat = 26
        var dimmed = false
        /// The hero look (PLAY, CUE).
        var hero: Bool { role == .play || heroKey }
        var heroKey = false
        /// CUE held down: the hero fill.
        var filled = false
    }

    var face = Face() {
        didSet {
            guard face != oldValue else { return }
            ideal = nil
            needsDisplay = true
            if face.enabled != oldValue.enabled { alphaValue = face.enabled ? 1 : 0.4 }
            if face.title != oldValue.title || face.icon != oldValue.icon { updateA11y() }
            updateBlink()
        }
    }
    var inRail = false { didSet { if inRail != oldValue { needsDisplay = true } } }
    var help = "" { didSet { if help != oldValue { updateTip(); updateA11y() } } }
    var reason: String? { didSet { if reason != oldValue { updateTip(); if face.enabled != (reason == nil) { face.enabled = reason == nil } } } }
    var onRefuse: (String) -> Void = { _ in }
    var action: () -> Void = {}
    /// Hold keys (CUE): down / up instead of a click.
    var hold: ((Bool) -> Void)?
    /// Called when the key's ideal width may have changed (title, icon, badge).
    var a11yLabel: String?

    private(set) var hover = false { didSet { if hover != oldValue { needsDisplay = true; updateBlinkImage() } } }
    private(set) var pressed = false { didSet { if pressed != oldValue { needsDisplay = true; pressScale(); updateBlinkImage() } } }
    private var blinkLayer: PKBlinkLayer?
    private var blinkFor: (Face, CGSize, Bool, Bool)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    /// Kept in its rail but not one of its keys now (`PKRail.set`).
    var parked = false { didSet { if parked != oldValue { isHidden = parked } } }
    override func viewDidMoveToSuperview() { super.viewDidMoveToSuperview(); if superview != nil { parked = false } }
    convenience init(_ f: Face, help: String, action: @escaping () -> Void = {}) {
        self.init(frame: .zero)
        face = f
        alphaValue = f.enabled ? 1 : 0.4
        self.help = help
        self.action = action
        updateTip(); updateA11y()
    }
    required init?(coder: NSCoder) { fatalError() }

    private func updateTip() {
        let t = reason.map { "\(help)\n\($0)" } ?? help
        if toolTip != t { toolTip = t }
        setAccessibilityHelp(t)
    }
    private func updateA11y() { setAccessibilityLabel(a11yLabel ?? (face.title.isEmpty ? help : face.title)) }

    // MARK: metrics

    /// CUE: `Typo.label(height < 24 ? 9.5 : 10)`; other keys `height < 22`.
    static func titleFont(_ f: Face) -> NSFont { PKFont.label(f.height < (f.heroKey ? 24 : 22) ? 9.5 : 10) }
    static func iconSize(_ f: Face) -> CGFloat { f.role == .play ? 12 : f.height < 22 ? 10 : 11 }

    /// The label's ideal width (icon · title · badge, 4 pt apart).
    static func labelWidth(_ f: Face) -> CGFloat {
        var parts: [CGFloat] = []
        if let i = f.icon, let img = PKFont.symbol(i, iconSize(f)) { parts.append(img.size.width) }
        if !f.title.isEmpty { parts.append(PKFont.width(f.title, titleFont(f), kern: 1)) }
        if let b = f.badge, let img = PKFont.symbol(b, 8, .bold) { parts.append(img.size.width) }
        return parts.reduce(0, +) + CGFloat(max(parts.count - 1, 0)) * 4
    }

    /// The width the key takes (SwiftUI: fixed width, else label + padding, at least 22 / 28; hero keys at least
    /// `width`, growing for a longer label).
    static func width(_ f: Face) -> CGFloat {
        if f.hero { return max(f.width ?? 44, labelWidth(f) + 16) }
        if let w = f.width { return max(w, f.height < 24 ? 22 : 28) }
        let pad: CGFloat = f.height < 24 || f.title.count == 1 ? 6 : 8
        return max(labelWidth(f) + 2 * pad, f.height < 24 ? 22 : 28)
    }
    static func height(_ f: Face) -> CGFloat { f.hero ? f.height + 4 : f.height }
    /// [r32] Measured once per face (each layout of a deck asked every key several times).
    private var ideal: CGFloat?
    var idealWidth: CGFloat { if let w = ideal { return w }; let w = measuredWidth; ideal = w; return w }
    private var measuredWidth: CGFloat { Self.width(face) }
    var idealHeight: CGFloat { Self.height(face) }

    // MARK: drawing

    private var live: Bool { face.enabled && hover }

    override func setFrameSize(_ s: NSSize) {
        let changed = s != frame.size
        super.setFrameSize(s)
        if changed { needsDisplay = true }
    }

    override func draw(_ r: NSRect) { drawKey(blinkOn: false) }

    func drawKey(blinkOn: Bool) {
        let f = face
        let b = bounds
        if f.hero {
            let ringOn = f.lit || (f.blink && blinkOn)
            let fg: NSColor = f.filled ? PKColor.ink : f.lit ? PKColor.hi : ringOn ? f.color : hover && f.enabled ? PKColor.hi : PKColor.tube
            let fill: NSColor? = f.filled ? f.color : pressed ? f.color.withAlphaComponent(0.3) : f.lit ? f.color.withAlphaComponent(0.14) : hover && f.enabled ? PKColor.tint(0.06) : nil
            if let fill { fill.setFill(); b.fill() }
            PKColor.railBorder.setStroke()
            let o = NSBezierPath(rect: b.insetBy(dx: 0.5, dy: 0.5)); o.lineWidth = 1; o.stroke()
            let ring: NSColor = f.lit ? f.color : ringOn ? f.color.withAlphaComponent(0.7) : f.blink ? f.color.withAlphaComponent(0.22) : PKColor.tint(0.1)
            let rr = b.insetBy(dx: 3.5, dy: 3.5)
            NSGraphicsContext.saveGraphicsState()
            if f.lit { let s = NSShadow(); s.shadowColor = f.color; s.shadowBlurRadius = 4; s.shadowOffset = .zero; s.set() }
            ring.setStroke()
            let p = NSBezierPath(rect: rr); p.lineWidth = 1.5; p.stroke()
            NSGraphicsContext.restoreGraphicsState()
            drawLabel(fg, in: b)
        } else {
            let ledOn = f.lit || (f.blink && blinkOn)
            let solidToggle = f.role == .toggle && f.lit
            let toggleAlpha: CGFloat = pressed ? 1.0 : live ? 0.96 : 0.88
            let fg: NSColor = solidToggle
                ? PKContrast.on(f.color, alpha: Double(toggleAlpha))
                : f.dimmed && !f.lit ? PKColor.caution.withAlphaComponent(live ? 0.9 : 0.6)
                : f.lit || live ? PKColor.hi : PKColor.tube.withAlphaComponent(0.85)
            NSGraphicsContext.saveGraphicsState()
            let fill: NSColor? = solidToggle
                ? f.color.withAlphaComponent(toggleAlpha)
                : pressed ? f.color.withAlphaComponent(0.34)
                : f.lit ? f.color.withAlphaComponent(0.18)
                : live ? PKColor.tint(0.06) : nil
            if let fill { fill.setFill(); b.fill() }
            if ledOn && !solidToggle {
                NSGraphicsContext.saveGraphicsState()
                if f.lit { let s = NSShadow(); s.shadowColor = f.color; s.shadowBlurRadius = 3; s.shadowOffset = .zero; s.set() }
                (f.lit ? f.color : f.color.withAlphaComponent(0.7)).setFill()
                CGRect(x: b.minX, y: b.minY, width: b.width, height: 2).fill()
                NSGraphicsContext.restoreGraphicsState()
            }
            if inRail {
                (solidToggle ? PKColor.bg.withAlphaComponent(0.45) : PKColor.railDivider).setFill()
                CGRect(x: 0, y: 0, width: 1, height: b.height).fill()
            }
            NSGraphicsContext.restoreGraphicsState()
            if !inRail {
                (solidToggle ? f.color : PKColor.railBorder).setStroke()
                let o = NSBezierPath(rect: b.insetBy(dx: 0.5, dy: 0.5)); o.lineWidth = 1; o.stroke()
            }
            drawLabel(fg, in: b)
        }
    }

    private func drawLabel(_ c: NSColor, in b: CGRect) {
        let f = face
        let w = Self.labelWidth(f)
        var x = (b.midX - w / 2).rounded(.toNearestOrEven)
        let mid = b.midY
        if let i = f.icon, let img = PKFont.symbol(i, Self.iconSize(f)) {
            PKDraw.symbol(i, Self.iconSize(f), .semibold, color: c, center: CGPoint(x: x + img.size.width / 2, y: mid))
            x += img.size.width + 4
        }
        if !f.title.isEmpty {
            let tf = Self.titleFont(f)
            PKDraw.text(f.title, tf, color: c, kern: 1, x: x, midY: mid)
            x += PKFont.width(f.title, tf, kern: 1) + 4
        }
        if let bd = f.badge, let img = PKFont.symbol(bd, 8, .bold) {
            PKDraw.symbol(bd, 8, .bold, color: c, center: CGPoint(x: x + img.size.width / 2, y: mid))
        }
    }

    // MARK: blink

    private func updateBlink() {
        let on = face.blink && !face.lit && !PerformModel.isSnapshot
        if on {
            if blinkLayer == nil, let l = layer {
                let bl = PKBlinkLayer()
                bl.owner = self
                bl.contentsGravity = .resize
                l.addSublayer(bl)
                blinkLayer = bl
            }
            updateBlinkImage()
            if window != nil { blinkLayer?.start() }
        } else if let bl = blinkLayer {
            bl.stop(); bl.removeFromSuperlayer(); blinkLayer = nil; blinkFor = nil
        }
        // Snapshots: the "on" half of the blink, so a still shows the state.
        if PerformModel.isSnapshot && face.blink != snapshotBlink { snapshotBlink = face.blink; needsDisplay = true }
    }
    private var snapshotBlink = false

    private struct BlinkKey: Hashable { var face: Face; var w, h: CGFloat; var hover, pressed: Bool; var scale: CGFloat }
    private static var blinkImages: [BlinkKey: CGImage?] = [:]
    private func updateBlinkImage() {
        guard let bl = blinkLayer, bounds.width > 0, bounds.height > 0 else { return }
        let key = (face, bounds.size, hover, pressed)
        if let k = blinkFor, k.0 == key.0, k.1 == key.1, k.2 == key.2, k.3 == key.3 { return }
        blinkFor = key
        let scale = window?.backingScaleFactor ?? 2
        // Same face at the same size (CUE / PLAY on every deck, back and forth between 2 and 4 decks): drawn once.
        let ck = BlinkKey(face: face, w: bounds.width, h: bounds.height, hover: hover, pressed: pressed, scale: scale)
        let rep: CGImage?
        if let c = Self.blinkImages[ck] { rep = c } else {
            let img = NSImage(size: bounds.size, flipped: true) { [weak self] _ in
                self?.drawKey(blinkOn: true); return true
            }
            var r = CGRect(origin: .zero, size: bounds.size)
            rep = img.cgImage(forProposedRect: &r, context: nil, hints: [.ctm: AffineTransform(scale: scale)])
            if Self.blinkImages.count > 64 { Self.blinkImages.removeAll() }
            Self.blinkImages[ck] = rep
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        bl.frame = bounds
        bl.contentsScale = scale
        bl.contents = rep
        CATransaction.commit()
    }

    override func layout() {
        super.layout()
        if blinkLayer != nil { updateBlinkImage() }
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, let bl = blinkLayer { bl.removeAnimation(forKey: "blink"); blinkFor = nil; updateBlinkImage(); bl.start() }
    }

    // MARK: press

    private func pressScale() {
        guard face.hero, let l = layer else { return }
        let s: CGFloat = pressed ? 0.93 : 1
        let cx = bounds.midX, cy = bounds.midY
        var t = CATransform3DMakeTranslation(cx, cy, 0)
        t = CATransform3DScale(t, s, s, 1)
        t = CATransform3DTranslate(t, -cx, -cy, 0)
        let a: CABasicAnimation
        if pressed {
            a = CABasicAnimation(keyPath: "transform"); a.duration = 0.06; a.timingFunction = CAMediaTimingFunction(name: .easeOut)
        } else {
            let sp = CASpringAnimation(keyPath: "transform"); sp.mass = 1; sp.stiffness = 632; sp.damping = 27.6
            sp.duration = sp.settlingDuration; a = sp
        }
        a.fromValue = l.presentation()?.transform ?? l.transform
        a.toValue = t
        l.transform = t
        l.add(a, forKey: "press")
    }

    // MARK: input

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {
        pressed = true
        if let hold {
            if let reason { onRefuse(reason) } else { hold(true) }
            heldDown = reason == nil
        } else if onPress {
            click()
        }
    }
    /// [r35] Acts as the mouse goes down, as a deck's button does (a click takes ~80 ms to come back up).
    var onPress = false
    private var heldDown = false
    override func mouseDragged(with e: NSEvent) {
        if hold == nil { pressed = bounds.contains(convert(e.locationInWindow, from: nil)) }
    }
    override func mouseUp(with e: NSEvent) {
        let inside = bounds.contains(convert(e.locationInWindow, from: nil))
        pressed = false
        if let hold {
            if heldDown { hold(false) }
            heldDown = false
            return
        }
        if inside, !onPress { click() }
    }
    func click() { if let reason { onRefuse(reason) } else { action() } }
    override func accessibilityPerformPress() -> Bool {
        if let hold { if let reason { onRefuse(reason) } else { hold(true); hold(false) } } else { click() }
        return true
    }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

/// A group of deck keys fused into one outlined rail (PerformDeckGroup). Lays its keys out left to right at their
/// ideal widths (or stretches them evenly with `fill`), all as tall as the tallest.
@MainActor final class PKRail: PKView {
    private(set) var keys: [NSView] = []
    private let border = CALayer()
    /// Pads: equal widths filling the rail.
    var fill = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        layer?.cornerRadius = 0
        layer?.masksToBounds = true
        border.borderWidth = 1
        border.borderColor = PKColor.railBorder.cgColor
        border.cornerRadius = 0
        border.actions = ["bounds": NSNull(), "position": NSNull()]
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(_ ks: [NSView]) {
        if ks.map(ObjectIdentifier.init) == keys.map(ObjectIdentifier.init) { return }
        // [r32] A key this layout doesn't show stays, hidden: taken out, AppKit made its layer again on every 2 ⇄ 4 switch.
        for k in keys where !ks.contains(where: { $0 === k }) { if let k = k as? PKKey { k.parked = true } else { k.removeFromSuperview() } }
        keys = ks
        for k in ks {
            if k.superview !== self { addSubview(k) }
            (k as? PKKey)?.inRail = true
            (k as? PKKey)?.parked = false
        }
        needsLayout = true
    }

    private var shown: [NSView] { keys.filter { !$0.isHidden } }
    var idealWidth: CGFloat { shown.reduce(0) { $0 + Self.w($1) } }
    var idealHeight: CGFloat { shown.map { ($0 as? PKKey)?.idealHeight ?? ($0 as? PKPad)?.idealHeight ?? $0.frame.height }.max() ?? 0 }
    static func w(_ v: NSView) -> CGFloat { (v as? PKKey)?.idealWidth ?? v.frame.width }

    override func layout() {
        super.layout()
        let ks = shown
        var x: CGFloat = 0
        if fill, !ks.isEmpty {
            let w = bounds.width / CGFloat(ks.count)
            for (i, k) in ks.enumerated() {
                let x0 = (CGFloat(i) * w).rounded(), x1 = (CGFloat(i + 1) * w).rounded()
                place(k, CGRect(x: x0, y: 0, width: x1 - x0, height: bounds.height))
            }
        } else {
            for k in ks {
                let w = Self.w(k)
                place(k, CGRect(x: x, y: 0, width: w, height: bounds.height))
                x += w
            }
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        border.frame = bounds
        if border.superlayer !== layer || layer?.sublayers?.last !== border { layer?.addSublayer(border) }
        CATransaction.commit()
    }
    override func didAddSubview(_ v: NSView) {
        super.didAddSubview(v)
        if border.superlayer != nil { layer?.addSublayer(border) }
    }
}

/// A hot-cue pad (PerformHotCuePad): set = solid colour, empty = a colour LED edge on top; click sets or jumps,
/// ⇧/⌥-click clears; right-click: Clear. The whole pad plays: no × in its corner, which a quick hand hit mid-set.
@MainActor final class PKPad: PKView {
    let d: Int, i: Int
    weak var model: PerformModel?
    var at: Double? { didSet { if at != oldValue { needsDisplay = true; updateTip() } } }
    var reason: String? { didSet { if reason != oldValue { alphaValue = reason == nil ? 1 : 0.38; needsDisplay = true } } }
    var compact = false { didSet { if compact != oldValue { needsDisplay = true } } }
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    private var pressed = false { didSet { if pressed != oldValue { needsDisplay = true } } }
    private let c: NSColor

    init(d: Int, i: Int, model: PerformModel) {
        self.d = d; self.i = i; self.model = model
        c = PKColor.hex(PerformColors.pads[i])
        super.init(frame: .zero)
        keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(PerfS.padA11y(performPadLetter(i)))
        updateTip()
        uiAnchor("perf.pad.\(d).\(i)")
    }
    required init?(coder: NSCoder) { fatalError() }

    var idealHeight: CGFloat { compact ? 20 : 24 }

    private func updateTip() {
        let p = performPadLetter(i)
        let t = at.map { PerfS.padSetHelp(p, PerformTimeText.precise($0)) } ?? PerfS.padEmptyHelp(p)
        toolTip = t
        setAccessibilityHelp(t)
    }

    override func setFrameSize(_ s: NSSize) {
        let changed = s != frame.size
        super.setFrameSize(s)
        if changed { needsDisplay = true }
    }

    private static func mmss(_ s: Double) -> String {
        guard s.isFinite else { return "00:00" }
        let t = Int(min(max(s, 0), 359_999))
        return String(format: "%02d:%02d", t / 60, t % 60)
    }

    override func draw(_ r: NSRect) {
        let b = bounds
        let live = hover && reason == nil
        let num = performPadLetter(i)
        if let at {
            let bodyAlpha: CGFloat = pressed ? 0.34 : live ? 0.22 : 0.14
            c.withAlphaComponent(bodyAlpha).setFill()
            b.fill()

            let badgeW: CGFloat = compact ? 13 : 15
            let restX = 1 + badgeW
            let restW = b.width - restX
            let tsFull = Self.mmss(at)
            var chosenTS: (String, NSFont, CGFloat)?
            for sz in [CGFloat(9), 8.5, 8] {
                let f = PKFont.mono(sz)
                let tw = PKFont.width(tsFull, f)
                if tw + 2 <= restW { chosenTS = (tsFull, f, tw); break }
            }
            if chosenTS == nil {
                let tsShort = PerformTimeText.short(at)
                let f = PKFont.mono(8)
                let tw = PKFont.width(tsShort, f)
                if tw + 2 <= restW { chosenTS = (tsShort, f, tw) }
            }

            let badgeAlpha: CGFloat = pressed ? 1.0 : live ? 0.96 : 0.92
            let badgeInk = PKContrast.on(c, alpha: Double(badgeAlpha))
            let nf = PKFont.label(compact ? 9 : 9.5)
            let nw = PKFont.width(num, nf)

            if let (ts, tf, tw) = chosenTS {
                c.withAlphaComponent(badgeAlpha).setFill()
                CGRect(x: 1, y: 0, width: badgeW, height: b.height).fill()
                PKDraw.text(num, nf, color: badgeInk, x: (1 + (badgeW - nw) / 2).rounded(.toNearestOrEven), midY: b.midY)
                PKDraw.text(ts, tf, color: PKColor.hi, x: (restX + (restW - tw) / 2).rounded(.toNearestOrEven), midY: b.midY)
            } else {
                c.withAlphaComponent(badgeAlpha).setFill()
                b.fill()
                PKDraw.text(num, nf, color: badgeInk, x: (b.midX - nw / 2).rounded(.toNearestOrEven), midY: b.midY)
            }
            PKColor.railDivider.setFill()
            CGRect(x: 0, y: 0, width: 1, height: b.height).fill()
        } else {
            let fill: NSColor? = pressed ? c.withAlphaComponent(0.25) : live ? c.withAlphaComponent(0.08) : nil
            if let fill { fill.setFill(); b.fill() }
            PKColor.railDivider.setFill()
            CGRect(x: 0, y: 0, width: 1, height: b.height).fill()
            let nf = PKFont.label(compact ? 9 : 10)
            let nw = PKFont.width(num, nf)
            PKDraw.text(num, nf, color: live ? PKColor.muted : PKColor.faint, x: (b.midX - nw / 2).rounded(.toNearestOrEven), midY: b.midY)
        }
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    /// [r35] A set pad sounds as it goes down; setting and clearing one still wait for the button to come up.
    private var fired = false
    override func mouseDown(with e: NSEvent) {
        pressed = true
        fired = at != nil && reason == nil && e.modifierFlags.isDisjoint(with: [.shift, .option, .control])
        if fired { press([]) }
    }
    override func mouseUp(with e: NSEvent) {
        pressed = false
        if fired { fired = false; return }
        let p = convert(e.locationInWindow, from: nil)
        guard bounds.contains(p) else { return }
        press(e.modifierFlags)
    }
    private func press(_ mods: NSEvent.ModifierFlags) {
        guard let m = model else { return }
        if let reason { m.refuse(d, reason); return }
        if at != nil && (mods.contains(.shift) || mods.contains(.option)) { m.clearHotcue(d, i) } else { m.hotcue(d, i) }
    }
    override func accessibilityPerformPress() -> Bool { press([]); return true }
    override func menu(for event: NSEvent) -> NSMenu? {
        guard at != nil else { return nil }
        let menu = NSMenu()
        menu.addItem(PKMenuItem(PerfS.clearPad(performPadLetter(i))) { [weak self] in guard let self else { return }; self.model?.clearHotcue(self.d, self.i) })
        return menu
    }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

/// An NSMenuItem running a closure.
final class PKMenuItem: NSMenuItem {
    private let run: () -> Void
    init(_ title: String, symbol: String? = nil, enabled: Bool = true, _ run: @escaping () -> Void) {
        self.run = run
        super.init(title: title, action: #selector(fire), keyEquivalent: "")
        target = self
        isEnabled = enabled
        if let symbol { image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil) }
    }
    required init(coder: NSCoder) { fatalError() }
    @objc private func fire() { run() }
}

/// The tempo range picker (±8 / ±16 / ±50) as a rail, with an optional RANGE label (PerformRangePicker).
@MainActor final class PKRangePicker: PKView {
    let d: Int
    weak var model: PerformModel?
    var onRefuse: (String) -> Void = { _ in }
    var label = true { didSet { if label != oldValue { show(title, label); needsLayout = true } } }
    var narrow = false { didSet { if narrow != oldValue { needsLayout = true; rail.needsDisplay = true } } }
    var range: Double = 8 { didSet { if range != oldValue { needsLayout = true; rail.needsDisplay = true; rail.setAccessibilityValue("±\(Int(range))") } } }
    static let full: [Double] = [8, 16, 50]
    /// [ctlview] What the unit's own button steps through; a range that is none of them is shown as well.
    var choices = PKRangePicker.full { didSet { if choices != oldValue { needsLayout = true; rail.needsDisplay = true } } }
    var opts: [Double] { choices.contains { abs($0 - range) < 0.5 } ? choices : (choices + [range]).sorted() }
    private let title = PKLabel(PerfS.rangeTitle, font: PKFont.label(9), color: PKColor.faint, kern: 1.2)
    private let rail = Opts()

    init(d: Int, model: PerformModel) {
        self.d = d; self.model = model
        super.init(frame: .zero)
        addSubview(title)
        addSubview(rail)
        rail.owner = self
        toolTip = PerfS.rangeHelp
        rail.setAccessibilityElement(true)
        rail.setAccessibilityRole(.radioGroup)
        rail.setAccessibilityLabel(PerfS.rangeTitle)
        uiAnchor("perfctl.range.\(d)")
    }
    required init?(coder: NSCoder) { fatalError() }

    var optW: CGFloat { narrow ? 25 : 30 }
    var idealWidth: CGFloat { (label ? title.ideal.width + 5 : 0) + CGFloat(opts.count) * optW }
    var idealHeight: CGFloat { 20 }

    override func layout() {
        super.layout()
        var x: CGFloat = 0
        if label {
            let t = title.ideal
            title.place(in: CGRect(x: 0, y: ((bounds.height - t.height) / 2).rounded(), width: t.width, height: t.height))
            x = t.width + 5
        }
        place(rail, CGRect(x: x, y: ((bounds.height - 20) / 2).rounded(), width: CGFloat(opts.count) * optW, height: 20))
    }

    fileprivate func pick(_ p: Double) {
        guard let m = model else { return }
        if m.audioOn { m.setPitchRange(d, p) } else { onRefuse(PerfS.audioOffHint) }
    }

    fileprivate final class Opts: PKView {
        weak var owner: PKRangePicker?
        override init(frame: NSRect) {
            super.init(frame: frame)
            layer?.cornerRadius = 0
            layer?.masksToBounds = true
        }
        required init?(coder: NSCoder) { fatalError() }
        override func setFrameSize(_ s: NSSize) {
        let changed = s != frame.size
        super.setFrameSize(s)
        if changed { needsDisplay = true }
    }

    override func draw(_ r: NSRect) {
            guard let o = owner else { return }
            let w = o.optW
            for (k, p) in o.opts.enumerated() {
                let on = abs(o.range - p) < 0.5
                let cell = CGRect(x: CGFloat(k) * w, y: 0, width: w, height: bounds.height)
                if on {
                    PKColor.sign.withAlphaComponent(0.2).setFill(); cell.fill()
                    NSGraphicsContext.saveGraphicsState()
                    let s = NSShadow(); s.shadowColor = PKColor.sign; s.shadowBlurRadius = 3; s.shadowOffset = .zero; s.set()
                    PKColor.sign.setFill(); CGRect(x: cell.minX, y: 0, width: w, height: 2).fill()
                    NSGraphicsContext.restoreGraphicsState()
                }
                if k > 0 { PKColor.railDivider.setFill(); CGRect(x: cell.minX, y: 0, width: 1, height: bounds.height).fill() }
                let s = "±\(Int(p))"
                let f = PKFont.mono(9.5)
                let tw = PKFont.width(s, f)
                PKDraw.text(s, f, color: on ? PKColor.hi : PKColor.muted, x: (cell.midX - tw / 2).rounded(.toNearestOrEven), midY: cell.midY)
            }
            PKColor.railBorder.setStroke()
            let b = NSBezierPath(rect: bounds.insetBy(dx: 0.5, dy: 0.5))
            b.lineWidth = 1; b.stroke()
        }
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
        override func mouseDown(with e: NSEvent) {}
        override func mouseUp(with e: NSEvent) {
            guard let o = owner else { return }
            let p = convert(e.locationInWindow, from: nil)
            guard bounds.contains(p) else { return }
            let k = min(max(Int(p.x / o.optW), 0), o.opts.count - 1)
            o.pick(o.opts[k])
        }
        override func accessibilityPerformIncrement() -> Bool { step(1) }
        override func accessibilityPerformDecrement() -> Bool { step(-1) }
        private func step(_ s: Int) -> Bool {
            guard let o = owner else { return false }
            let k = o.opts.firstIndex { abs($0 - o.range) < 0.5 } ?? 0
            o.pick(o.opts[min(max(k + s, 0), o.opts.count - 1)])
            return true
        }
    }
}

/// SummitUI `Segmented` (compact): flat options in an outlined box; the selected one tinted with a sign-blue edge.
@MainActor final class PKSegmented: PKView {
    var options: [String] { didSet { if options != oldValue { needsDisplay = true } } }
    var selected = 0 { didSet { if selected != oldValue { needsDisplay = true; setAccessibilityValue(options.indices.contains(selected) ? options[selected] : "") } } }
    var onPick: (Int) -> Void = { _ in }
    let compact: Bool

    init(_ options: [String], compact: Bool = true) {
        self.options = options; self.compact = compact
        super.init(frame: .zero); keepsContents = true
        layer?.cornerRadius = 0
        layer?.masksToBounds = true
        setAccessibilityElement(true)
        setAccessibilityRole(.radioGroup)
    }
    required init?(coder: NSCoder) { fatalError() }

    private var font: NSFont { PKFont.label(compact ? 10 : 10.5) }
    private var pad: CGFloat { compact ? 8 : 11 }
    private func w(_ k: Int) -> CGFloat { PKFont.width(options[k].uppercased(), font, kern: 1.2) + 2 * pad }
    var idealWidth: CGFloat { options.indices.reduce(0) { $0 + w($1) } }
    var idealHeight: CGFloat { compact ? 22 : 26 }
    var segmentCenters: [CGFloat] {
        var x: CGFloat = 0
        return options.indices.map { k in defer { x += w(k) }; return x + w(k) / 2 }
    }

    override func setFrameSize(_ s: NSSize) {
        let changed = s != frame.size
        super.setFrameSize(s)
        if changed { needsDisplay = true }
    }

    override func draw(_ r: NSRect) {
        var x: CGFloat = 0
        let px = PKHairline.px(self)
        for k in options.indices {
            let cw = w(k)
            let cell = CGRect(x: x, y: 0, width: cw, height: bounds.height)
            let on = k == selected
            if on {
                PKColor.sign.withAlphaComponent(0.24).setFill(); cell.fill()
                PKColor.sign.setStroke()
                let b = NSBezierPath(rect: cell.insetBy(dx: 0.5, dy: 0.5)); b.lineWidth = 1; b.stroke()
            }
            PKDraw.text(options[k].uppercased(), font, color: on ? PKColor.hi : PKColor.muted, kern: 1.2, x: cell.minX + pad, midY: cell.midY)
            if k < options.count - 1 && k + 1 != selected && !on {
                PKColor.line.setFill(); CGRect(x: cell.maxX, y: (bounds.height - 12) / 2, width: px, height: 12).fill()
            }
            x += cw
        }
        PKColor.line.setStroke()
        let b = NSBezierPath(rect: bounds.insetBy(dx: 0.5, dy: 0.5))
        b.lineWidth = 1; b.stroke()
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        guard bounds.contains(p) else { return }
        var x: CGFloat = 0
        for k in options.indices {
            x += w(k)
            if p.x < x { if k != selected { selected = k; onPick(k) }; return }
        }
    }
    override func accessibilityPerformIncrement() -> Bool { pick(selected + 1) }
    override func accessibilityPerformDecrement() -> Bool { pick(selected - 1) }
    private func pick(_ k: Int) -> Bool {
        let k = min(max(k, 0), options.count - 1)
        if k != selected { selected = k; onPick(k) }
        return true
    }
}
