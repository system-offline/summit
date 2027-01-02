import AppKit
import Observation
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [akdecks] The AppKit kit for Perform's deck panels, mixer and screen container (user decision 2026-12-20: the hot
// UI is AppKit + Metal/CALayer; look and behaviour identical to the SwiftUI version it replaces). Rules:
// - layout is computed by the owner (manual frames, once per size / deck count / content change), never asked of
//   children per frame; no view here has an intrinsic size that changes while playing;
// - discrete state comes in through `PKObservation` (withObservationTracking, coalesced to one refresh per run-loop
//   turn), frame-rate values through `PerformFrameSink`s (LiveKit);
// - every control keeps its SwiftUI twin's accessibility (role, label, value, press) and tooltip, and its UIQA anchor
//   (`view.uiAnchor(id)`).

// MARK: - colours and fonts

@MainActor enum PKColor {
    static let bg = NSColor(Tokens.bg)
    static let text = NSColor(Tokens.text)
    static let muted = NSColor(Tokens.muted)
    static let faint = NSColor(Tokens.faint)
    static let hi = NSColor(Tokens.hi)
    static let tube = NSColor(Tokens.tube)
    static let sign = NSColor(Tokens.sign)
    static let cyan = NSColor(Tokens.cyan)
    static let green = NSColor(Tokens.green)
    static let violet = NSColor(Tokens.violet)
    static let danger = NSColor(Tokens.danger)
    static let ink = NSColor(Tokens.ink)
    static let line = NSColor(Tokens.line)
    static let lineSoft = NSColor(Tokens.lineSoft)
    static let raised = NSColor(Tokens.raised)
    static func tint(_ a: Double) -> NSColor { NSColor(Tokens.tint(a)) }
    static let railBorder = NSColor(PerformDeckInk.railBorder)
    static let railDivider = NSColor(PerformDeckInk.railDivider)
    static let cue = NSColor(PerformDeckInk.cue)
    static let caution = NSColor(PerformDeckInk.caution)
    private static var decks: [NSColor] = []
    static func deck(_ d: Int) -> NSColor {
        if decks.isEmpty { decks = PerformColors.deck.map { NSColor(Color(hex: $0)) } }
        return decks[max(d, 0) % decks.count]
    }
    static func hex(_ h: UInt32) -> NSColor { NSColor(Color(hex: h)) }
}

/// The SwiftUI `Typo` fonts as NSFonts (cached).
@MainActor enum PKFont {
    /// `Typo.label(size)`: Exo 2 semibold. All PK fonts come from `Typo.nsFont` (whole points like SwiftUI's
    /// `.custom(_:size:)`, wght / opsz axes): one implementation for every AppKit port.
    static func ui(_ s: CGFloat) -> CGFloat { Typo.swiftUISize(s) }
    static func label(_ s: CGFloat) -> NSFont { Typo.nsLabel(s) }
    /// `Typo.body(size, weight)`: Inter.
    static func body(_ s: CGFloat, _ w: NSFont.Weight = .regular) -> NSFont { Typo.nsBody(s, weight: w) }
    /// A variable font at a `wght` axis value (SwiftUI's `.weight(.semibold)` on a custom variable font is wght 600).
    static func variable(_ family: String, _ size: CGFloat, _ wght: CGFloat) -> NSFont? {
        guard NSFont(name: family, size: size) != nil else { return nil }
        let w: NSFont.Weight = wght < 350 ? .light : wght < 450 ? .regular : wght < 550 ? .medium : wght < 650 ? .semibold : .bold
        return Typo.nsFont(family, size, weight: w)
    }
    /// `Typo.mono(size)`: Inter with monospaced digits.
    static func mono(_ s: CGFloat) -> NSFont { Typo.nsMono(s) }
    /// `Typo.display(size)`: Michroma.
    static func display(_ s: CGFloat) -> NSFont { Typo.nsDisplay(s) }
    /// SF Symbols at a point size and weight (`.font(.system(size:weight:))`).
    static func symbol(_ name: String, _ size: CGFloat, _ w: NSFont.Weight = .semibold) -> NSImage? {
        let k = SymbolKey(name: name, size: size, weight: w.rawValue)
        if let i = images[k] { return i }
        let i = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: size, weight: w))
        images[k] = i
        return i
    }
    private struct SymbolKey: Hashable { var name: String, size: CGFloat, weight: CGFloat }
    private static var images: [SymbolKey: NSImage?] = [:]

    /// The height SwiftUI gives one line of `font` (its line box: ascender + descender + leading, as Text lays it out).
    static func lineHeight(_ f: NSFont) -> CGFloat {
        let k = "\(f.fontName)|\(f.pointSize)"
        if let h = heights[k] { return h }
        let h = (f.ascender - f.descender + f.leading).rounded(.up)
        heights[k] = h
        return h
    }
    private static var heights: [String: CGFloat] = [:]
    /// The layout box SwiftUI gives one line of Text: its line height (with the app's fonts registered).


    static func box(_ f: NSFont) -> CGFloat { lineHeight(f) }

    private struct WidthKey: Hashable { var font: NSFont, kern: CGFloat, text: String }
    private static var widths: [WidthKey: CGFloat] = [:]
    /// Width of a string as SwiftUI's Text draws it (`tracking` after every glyph), cached.
    /// `LiveFont.width` (the widest digit pattern: 11 string measures), memoized: layout asks every pass.
    private static var liveWidths: [WidthKey: CGFloat] = [:]
    static func liveWidth(_ sample: String, _ f: NSFont) -> CGFloat {
        let k = WidthKey(font: f, kern: 0, text: sample)
        if let w = liveWidths[k] { return w }
        let w = LiveFont.width(sample, f)
        liveWidths[k] = w
        return w
    }
    static func width(_ s: String, _ f: NSFont, kern: CGFloat = 0) -> CGFloat {
        let k = WidthKey(font: f, kern: kern, text: s)
        if let w = widths[k] { return w }
        // SwiftUI's Text box: the tracked run (trailing tracking included), rounded up to a point (PK_METRICS checks it)
        let w = NSAttributedString(string: s, attributes: attrs(f, kern: kern)).size().width.rounded(.up)
        if widths.count > 4000 { widths.removeAll() }
        widths[k] = w
        return w
    }
    /// `kern` is SwiftUI's tracking, as `.kern` (AppKit draws `.tracking` doubled).
    static func attrs(_ f: NSFont, kern: CGFloat = 0, color: NSColor? = nil, align: NSTextAlignment? = nil, truncate: Bool = false) -> [NSAttributedString.Key: Any] {
        var a: [NSAttributedString.Key: Any] = [.font: f]
        if kern != 0 { a[.kern] = kern }
        if let color { a[.foregroundColor] = color }
        if align != nil || truncate {
            let p = NSMutableParagraphStyle()
            if let align { p.alignment = align }
            if truncate { p.lineBreakMode = .byTruncatingTail }
            a[.paragraphStyle] = p
        }
        return a
    }
}

// MARK: - observation

/// Runs `body` now and again (once per run-loop turn at most) whenever an observable value it read changes: AppKit's
/// `withObservationTracking` loop. `body` must read only discrete state (frame-rate values are read untracked).
@MainActor final class PKObservation {
    private let body: @MainActor () -> Void
    private var scheduled = false
    private(set) var cancelled = false
    /// Refreshes run (tests).
    static var runs = 0

    /// The first run is on the next main-queue turn: a view is often put in its window inside SwiftUI's update, and a
    /// tracking scope opened there merges into SwiftUI's (its reads would invalidate the SwiftUI view, and its own
    /// onChange never fired: the deck panels stayed at their first state).
    init(_ body: @escaping @MainActor () -> Void) {
        self.body = body
        scheduled = true
        Self.next { [weak self] in self?.scheduled = false; self?.fire() }
    }

    func cancel() { cancelled = true }

    /// The next main run-loop turn. A run-loop block rather than the main dispatch queue: it also runs in nested
    /// run loops (menu tracking, live resize, test pumps), where main-queue blocks wait.
    nonisolated static func next(_ f: @escaping @MainActor () -> Void) {
        RunLoop.main.perform(inModes: [.common]) { MainActor.assumeIsolated { f() } }
        CFRunLoopWakeUp(CFRunLoopGetMain())
    }

    private func run() {
        guard !cancelled else { return }
        Self.runs += 1
        withObservationTracking { body() } onChange: { [weak self] in
            Self.next { self?.fire() }
        }
    }

    private func fire() {
        guard !cancelled else { return }
        run()
    }
}

// MARK: - base view

/// A flipped, layer-backed view with no intrinsic size; subclasses lay out their children in `layout()`.
@MainActor class PKView: NSView {
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}
    /// Anchored containers report their own size as the size they want (UIQA reads `fittingSize` as the ideal).
    override var fittingSize: NSSize { bounds.size }
    /// A view added later (a deck row's new mode) may be a frame sink: the screen recollects its sinks.
    override func didAddSubview(_ v: NSView) {
        super.didAddSubview(v)
        var p = superview
        while let s = p { if let sv = s as? PKScreenView { sv.sinksChanged(); break }; p = s.superview }
    }
    /// Sets the frame only when it changed (no needless layout passes).
    func place(_ v: NSView, _ r: CGRect) { if v.frame != r { v.frame = r } }
    func show(_ v: NSView, _ on: Bool) { if v.isHidden == on { v.isHidden = !on } }

    /// [akdecks] Draw `draw(_:)` into the view's own `layer.contents` (`PKKeptDraw`) instead of AppKit's backing
    /// store, which AppKit throws away while the view is hidden: a screen drawn ahead at idle keeps its pixels, and
    /// showing it draws nothing.
    var keepsContents = false {
        didSet {
            if keepsContents != oldValue {
                if keepsContents { Self.dirtyKept.add(self) } else { Self.dirtyKept.remove(self) }
                needsDisplay = true
            }
        }
    }
    override var wantsUpdateLayer: Bool { keepsContents }
    private static let baseDrawIMP = NSView.instanceMethod(for: #selector(NSView.draw(_:)))
    private static var drawsCache: [ObjectIdentifier: Bool] = [:]
    private static let dirtyKept = NSHashTable<PKView>.weakObjects()
    private var hasCustomDraw: Bool {
        let k = ObjectIdentifier(type(of: self))
        if let b = Self.drawsCache[k] { return b }
        let b = type(of: self).instanceMethod(for: #selector(NSView.draw(_:))) != Self.baseDrawIMP
        Self.drawsCache[k] = b
        return b
    }
    static func flushDirtyKept(in root: NSView) {
        guard dirtyKept.count > 0 else { return }
        for v in dirtyKept.allObjects where v.keepsContents && v.isDescendant(of: root) && !v.isHiddenOrHasHiddenAncestor && !v.bounds.isEmpty {
            if v.keptDirty {
                v.superNeedsDisplayAndLayer()
            } else {
                dirtyKept.remove(v)
            }
        }
    }
    private func superNeedsDisplayAndLayer() {
        super.needsDisplay = true
        layer?.setNeedsDisplay()
    }
    /// Bumped by every `needsDisplay = true` (which doesn't stick on a hidden view): drawn again only when it moved.
    private var keptVersion = 0
    private var keptDrawn = ""
    private var keptScale: CGFloat { window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2 }
    private var keptKey: String { "\(bounds.size)|\(keptVersion)|\(effectiveAppearance.name.rawValue)|\(keptScale)" }
    override var needsDisplay: Bool {
        get { super.needsDisplay }
        set {
            if newValue, keepsContents {
                keptVersion += 1
                Self.dirtyKept.add(self)
            }
            super.needsDisplay = newValue
        }
    }
    override func setFrameSize(_ s: NSSize) {
        let changed = s != frame.size
        super.setFrameSize(s)
        if changed, layerContentsRedrawPolicy != .never, keepsContents || hasCustomDraw { needsDisplay = true }
    }
    override func viewDidUnhide() {
        super.viewDidUnhide()
        invalidateDisplayIfNeeded()
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { invalidateDisplayIfNeeded() }
    }
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        invalidateDisplayIfNeeded()
    }
    private func invalidateDisplayIfNeeded() {
        guard layerContentsRedrawPolicy != .never, !bounds.isEmpty else { return }
        if keepsContents {
            if keptDirty {
                Self.dirtyKept.add(self)
                superNeedsDisplayAndLayer()
            }
        } else if hasCustomDraw {
            needsDisplay = true
        }
    }
    /// Its kept contents are out of date.
    var keptDirty: Bool { keepsContents && (keptKey != keptDrawn || layer?.contents == nil) }
    override func updateLayer() {
        guard keepsContents else { return }
        let k = keptKey
        guard k != keptDrawn || layer?.contents == nil else {
            Self.dirtyKept.remove(self)
            return
        }
        PKKeptDraw.render(self)
        if bounds.width >= 1, bounds.height >= 1, layer?.contents != nil {
            keptDrawn = k
            Self.dirtyKept.remove(self)
        } else {
            keptDrawn = ""
        }
    }
}

/// [akdecks] Renders a view's `draw(_:)` into a bitmap set as its layer's contents. AppKit purges the backing store
/// (the `ContentLayer` under a drawn view's layer) of hidden views; contents the view set itself stay.
@MainActor enum PKKeptDraw {
    private static let space = CGColorSpace(name: CGColorSpace.sRGB)!
    /// Renders so far (tests: what a step or a show drew).
    static var count = 0
    /// The width being drawn (a stretchable picture is drawn narrower than its view).
    private(set) static var width: CGFloat?
    /// `stretch`: everything but blank space and horizontal lines lies left of this x. The picture is then drawn once,
    /// that wide, and its last-but-few points stretch to any wider view: a width change draws nothing.
    static func render(_ v: NSView, stretch: CGFloat? = nil, margin: CGFloat = 0) {
        count += 1
        guard let layer = v.layer else { return }
        var b = v.bounds
        guard b.width >= 1, b.height >= 1 else { layer.contents = nil; return }
        var center = CGRect(x: 0, y: 0, width: 1, height: 1)
        if let s = stretch, b.width >= s + 4 + margin {
            b.size.width = s + 4 + margin
            center = CGRect(x: (s + 1) / b.width, y: 0, width: 2 / b.width, height: 1)
        }
        width = b.width
        defer { width = nil }
        // The window's own colors: a picture in any other space is converted by Core Animation on every new picture
        // (more than drawing it).
        let space = v.window?.colorSpace?.cgColorSpace ?? Self.space
        let scale = v.window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        let w = Int((b.width * scale).rounded(.up)), h = Int((b.height * scale).rounded(.up))
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        else { return }
        ctx.scaleBy(x: scale, y: scale)
        if v.isFlipped { ctx.translateBy(x: 0, y: b.height); ctx.scaleBy(x: 1, y: -1) }
        ctx.translateBy(x: -b.minX, y: -b.minY)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: v.isFlipped)
        v.effectiveAppearance.performAsCurrentDrawingAppearance { v.draw(b) }
        NSGraphicsContext.restoreGraphicsState()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer.contentsScale = scale
        layer.contentsCenter = center
        layer.contents = ctx.makeImage()
        CATransaction.commit()
    }
}

/// Hairline divider: 1 px (`Hairline`).
@MainActor final class PKHairline: NSView {
    var color: NSColor { didSet { layer?.backgroundColor = color.cgColor } }
    init(_ color: NSColor = NSTokens.line) {
        self.color = color
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = color.cgColor
    }
    required init?(coder: NSCoder) { fatalError() }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    static func px(_ v: NSView?) -> CGFloat { 1 / (v?.window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2) }
}

// MARK: - text

/// A static label: SwiftUI `Text` with a font, colour and tracking, one line, sized to its string (`ideal`). Placed by
/// its owner with `PKLabel.box`: the same box and glyph position as the SwiftUI text it replaces (an NSTextField
/// insets its text 2 pt each side, so the field overhangs its text box by 2 pt left and right).
@MainActor final class PKLabel: NSTextField {
    private(set) var kern: CGFloat = 0
    var truncates = false { didSet { lineBreakMode = truncates ? .byTruncatingTail : .byClipping; cell?.truncatesLastVisibleLine = truncates } }
    /// Clicks pass through unless the label has a tooltip of its own.
    var passThrough = true

    convenience init(_ s: String = "", font: NSFont, color: NSColor, kern: CGFloat = 0, align: NSTextAlignment = .left) {
        self.init(labelWithString: "")
        self.font = font
        self.alignment = align
        self.kern = kern
        lineBreakMode = .byClipping
        maximumNumberOfLines = 1
        cell?.truncatesLastVisibleLine = false
        textColor = color
        wantsLayer = true
        set(s)
    }

    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}
    override func hitTest(_ point: NSPoint) -> NSView? { passThrough && toolTip == nil ? nil : super.hitTest(point) }

    func set(_ s: String, color: NSColor? = nil, font: NSFont? = nil) {
        var changed = false
        if let font, font != self.font { self.font = font; changed = true }
        if let color, color != textColor { textColor = color }
        if changed || s != text {
            text = s
            if kern != 0 || truncates {
                attributedStringValue = NSAttributedString(string: s, attributes: PKFont.attrs(self.font!, kern: kern, color: textColor, align: alignment, truncate: truncates))
            } else {
                stringValue = s
            }
        }
    }
    func setKern(_ k: CGFloat) { if k != kern { kern = k; let s = text; text = "\u{0}"; set(s) } }
    /// The text shown (kept here: NSTextField's `stringValue` copies through its cell).
    private(set) var text = "\u{0}"

    override var textColor: NSColor? {
        didSet {
            if kern != 0 || truncates, let f = font, oldValue != textColor {
                attributedStringValue = NSAttributedString(string: stringValue, attributes: PKFont.attrs(f, kern: kern, color: textColor, align: alignment, truncate: truncates))
            }
        }
    }

    /// The text's own size (SwiftUI Text's box): string width, one line high. Cached per text / font / kern (layout
    /// asks for it many times per pass).
    var ideal: CGSize {
        let f = font!
        if let c = idealCache, c.font === f, c.kern == kern, c.text == text { return c.size }
        let s = text
        let size = CGSize(width: PKFont.width(s, f, kern: kern), height: PKFont.box(f))
        idealCache = (s, f, kern, size)
        return size
    }
    private var idealCache: (text: String, font: NSFont, kern: CGFloat, size: CGSize)?

    /// Puts the label so its text sits in `box` (SwiftUI's frame for the Text).
    /// The field is one line high (its own line box), centred on the box like SwiftUI centres its glyphs.
    func place(in box: CGRect) {
        let lines: CGFloat = maximumNumberOfLines == 2 && box.height > PKFont.box(font!) * 1.5 ? 2 : 1
        let h = PKFont.lineHeight(font!) * lines
        let r = CGRect(x: box.minX - 2, y: (box.midY - h / 2 - PKLabel.dy).rounded(.toNearestOrEven), width: box.width + 4 + kern, height: h)
        if frame != r { frame = r }
    }
    /// How much lower an NSTextField draws its glyphs than SwiftUI's Text in the same box.
    static var dy: CGFloat = 0
}

// MARK: - icon button (SummitUI IconButton)

/// `IconButton`: a borderless SF Symbol button, (size + 16) × (size + 14); hover brightens and tints the back;
/// `active` tints it sign-blue; disabled 35 %.
@MainActor final class PKIconButton: PKView {
    var symbol: String { didSet { if symbol != oldValue { needsDisplay = true } } }
    let size: CGFloat
    var active = false { didSet { if active != oldValue { needsDisplay = true } } }
    var enabled = true { didSet { if enabled != oldValue { alphaValue = enabled ? 1 : 0.35 } } }
    var help: String? { didSet { if help != oldValue { toolTip = help; setAccessibilityHelp(help) } } }
    var action: () -> Void
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }

    init(_ symbol: String, size: CGFloat, help: String?, action: @escaping () -> Void) {
        self.symbol = symbol; self.size = size; self.action = action
        super.init(frame: CGRect(x: 0, y: 0, width: size + 16, height: size + 14))
        keepsContents = true
        self.help = help
        toolTip = help
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(help)
    }
    required init?(coder: NSCoder) { fatalError() }

    var ideal: CGSize { CGSize(width: size + 16, height: size + 14) }

    override func draw(_ r: NSRect) {
        if hover { PKColor.tint(0.06).setFill(); NSBezierPath(roundedRect: bounds, xRadius: Tokens.radius, yRadius: Tokens.radius).fill() }
        let c = active ? PKColor.sign : hover ? PKColor.hi : PKColor.muted
        PKDraw.symbol(symbol, size, .medium, color: c, center: CGPoint(x: bounds.midX, y: bounds.midY))
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        if enabled, bounds.contains(convert(e.locationInWindow, from: nil)) { action() }
    }
    override func accessibilityPerformPress() -> Bool { if enabled { action() }; return true }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

@MainActor enum PKHover {
    /// One hover tracking area that follows the view's bounds.
    static func track(_ v: NSView) {
        for t in v.trackingAreas where t.owner === v { v.removeTrackingArea(t) }
        v.addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: v))
    }
}

@MainActor enum PKDraw {
    /// Draws an SF Symbol tinted, centred on `center`.
    static func symbol(_ name: String, _ size: CGFloat, _ w: NSFont.Weight, color: NSColor, center: CGPoint) {
        guard let img = PKFont.symbol(name, size, w) else { return }
        let s = img.size
        let r = CGRect(x: (center.x - s.width / 2).rounded(), y: (center.y - s.height / 2).rounded(), width: s.width, height: s.height)
        tinted(img, color).draw(in: r)
    }
    /// [r34] Looked up on every draw of every icon: the key was a text with the colour's whole description in it.
    private struct TintKey: Hashable { var image: ObjectIdentifier, color: NSColor }
    private static var tints: [TintKey: NSImage] = [:]
    static func tinted(_ img: NSImage, _ c: NSColor) -> NSImage {
        let k = TintKey(image: ObjectIdentifier(img), color: c)
        if let t = tints[k] { return t }
        // [aklight] Rasterized once at 2× (a drawing-handler image re-ran the symbol lookup in CoreUI on every draw:
        // 14 ms of a screen's first frame drawing its keys); same pixels on a Retina display.
        let t: NSImage
        let scale: CGFloat = 2
        if let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: max(1, Int(ceil(img.size.width * scale))),
                                      pixelsHigh: max(1, Int(ceil(img.size.height * scale))), bitsPerSample: 8, samplesPerPixel: 4,
                                      hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
           let ctx = { rep.size = img.size; return NSGraphicsContext(bitmapImageRep: rep) }() {
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = ctx
            let r = CGRect(origin: .zero, size: img.size)
            img.draw(in: r)
            c.set()
            r.fill(using: .sourceAtop)
            NSGraphicsContext.restoreGraphicsState()
            t = NSImage(size: img.size)
            t.addRepresentation(rep)
        } else {
            t = NSImage(size: img.size, flipped: false) { r in
                img.draw(in: r)
                c.set()
                r.fill(using: .sourceAtop)
                return true
            }
        }
        if tints.count > 600 { tints.removeAll() }
        tints[k] = t
        return t
    }
    /// One line of text, vertically centred on `midY`, starting at `x` (SwiftUI Text's placement).
    static func text(_ s: String, _ f: NSFont, color: NSColor, kern: CGFloat = 0, x: CGFloat, midY: CGFloat) {
        let a = NSAttributedString(string: s, attributes: PKFont.attrs(f, kern: kern, color: color))
        let h = PKFont.lineHeight(f)
        a.draw(with: CGRect(x: x, y: (midY - h / 2).rounded(.toNearestOrEven), width: 10_000, height: h), options: [.usesLineFragmentOrigin])
    }
}

// MARK: - SwiftUI islands

/// [akdecks] A seam: a SwiftUI view that isn't Perform's hot path (owned by another area, or a popover-backed
/// widget) hosted inside the AppKit screen, with the shell's environment and `screenActive`. Reports its fitting size
/// to its owner when its content's size changes (`onResize`), never asks the window for a layout.
@MainActor final class PKIsland: NSHostingView<AnyView> {
    var onResize: (() -> Void)?
    private var lastFit: CGSize = .zero

    required init(rootView: AnyView) {
        super.init(rootView: rootView)
        sizingOptions = [.intrinsicContentSize]
    }
    @MainActor @preconcurrency required init?(coder: NSCoder) { fatalError() }

    /// Not passed up: islands are placed by hand (no Auto Layout), and NSView's invalidation would make the window run
    /// a whole layout pass per island per content change. A size change reaches the owner through `onResize`.
    override func invalidateIntrinsicContentSize() {
        guard let onResize else { return }
        PKObservation.next { [weak self] in
            guard let self else { return }
            let f = self.fittingSize
            if f != self.lastFit { self.lastFit = f; onResize() }
        }
    }
    /// The size its content wants (measured once per content change).
    var fit: CGSize {
        if lastFit == .zero { lastFit = fittingSize }
        return lastFit
    }
    func remeasure() { lastFit = fittingSize }
}

/// What every island gets: the shell's environment (AppModel, stores, router, art cache) and `screenActive`.
/// [akdecks] `active` (the islands' `screenActive`) stays true while the screen is hidden: flipping observed state on
/// a hide invalidated every island, and each re-rendered and laid out on the next show (the ~30 ms first-switch frame).
/// [swperf] WCAG contrast, and the text color (ink or white) that reads best on a filled pad.
enum PKContrast {
    static func luminance(_ c: (Double, Double, Double)) -> Double {
        func f(_ v: Double) -> Double { v <= 0.03928 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4) }
        return 0.2126 * f(c.0) + 0.7152 * f(c.1) + 0.0722 * f(c.2)
    }
    static func rgb(_ c: NSColor) -> (Double, Double, Double) {
        guard let s = c.usingColorSpace(.sRGB) else { return (0, 0, 0) }
        return (s.redComponent, s.greenComponent, s.blueComponent)
    }
    /// `c` at `alpha` over `under`.
    static func over(_ c: NSColor, _ alpha: Double, _ under: NSColor = PKColor.bg) -> (Double, Double, Double) {
        let a = rgb(c), b = rgb(under)
        return (a.0 * alpha + b.0 * (1 - alpha), a.1 * alpha + b.1 * (1 - alpha), a.2 * alpha + b.2 * (1 - alpha))
    }
    static func ratio(_ a: (Double, Double, Double), _ b: (Double, Double, Double)) -> Double {
        let x = luminance(a), y = luminance(b)
        return (max(x, y) + 0.05) / (min(x, y) + 0.05)
    }
    static func on(_ fill: NSColor, alpha: Double) -> NSColor {
        let f = over(fill, alpha)
        return ratio(rgb(PKColor.ink), f) >= ratio(rgb(PKColor.hi), f) ? PKColor.ink : PKColor.hi
    }
}

/// The screen suspends the islands' frame sinks itself (`PKScreenView.setActive`). `anchorsOff` (UI tests only)
/// turns the hidden screen's SwiftUI anchors off.
@MainActor @Observable final class PKScreenState {
    var active = true
    var anchorsOff = false
    /// Shown or hidden, for the AppKit views (observed by their PKObservations, never by an island).
    var shown = false
    @ObservationIgnored var app: AppModel?
    @ObservationIgnored var router: Router?
}

struct PKIslandRoot: View {
    let state: PKScreenState
    let content: AnyView
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if let app = state.app, let router = state.router {
            content
                .modifier(ShellEnvironment(model: app, router: router))
                .environment(\.screenActive, state.active)
                .environment(\.uiAnchorsOff, state.anchorsOff)
        } else {
            content.environment(\.screenActive, state.active)
        }
    }
}

extension PKScreenState {
    func island<V: View>(_ v: V) -> PKIsland {
        let i = PKIsland(rootView: AnyView(PKIslandRoot(state: self, content: AnyView(v))))
        i.identifier = NSUserInterfaceItemIdentifier("\(V.self)")
        return i
    }
}

// MARK: - popovers

@MainActor enum PKPopover {
    /// A transient popover (closes on Esc and a click outside) showing a SwiftUI view with the shell's environment.
    @discardableResult
    static func show<V: View>(_ v: V, state: PKScreenState, from view: NSView, below: Bool = true, width: CGFloat? = nil) -> NSPopover {
        if let p = coming.object(forKey: view) { return p }   // clicked again before it is there
        let p = NSPopover()
        p.behavior = .transient
        p.animates = true
        p.appearance = NSAppearance(named: .darkAqua)
        // SwiftUI's arrowEdge .bottom: below the view (in a flipped view's coordinates that is maxY).
        let edge: NSRectEdge = below == view.isFlipped ? .maxY : .minY
        opened(p, from: view)
        // [r37] A part per frame, like the shell's (its content, layout and window in the click's frame were 14 ms).
        coming.setObject(p, forKey: view)
        ShellRunLoop.after(0.2) { [weak view] in if let view, coming.object(forKey: view) === p { coming.removeObject(forKey: view) } }
        FramedPopover.stage(p, AnyView(PKIslandRoot(state: state, content: AnyView(v.frame(width: width)))), from: view, edge: edge, alive: { true }, lost: {})
        return p
    }
    private static let coming = NSMapTable<NSView, NSPopover>.weakToStrongObjects()

    private static let from = NSMapTable<NSPopover, NSView>.weakToWeakObjects()
    private static let closedAt = NSMapTable<NSView, NSNumber>.weakToStrongObjects()
    private static var watch: NSObjectProtocol?
    /// Remembers which button opened `p` (see `justClosed`).
    static func opened(_ p: NSPopover, from v: NSView) {
        from.setObject(v, forKey: p)
        guard watch == nil else { return }
        watch = NotificationCenter.default.addObserver(forName: NSPopover.willCloseNotification, object: nil, queue: nil) { n in
            MainActor.assumeIsolated {
                guard let p = n.object as? NSPopover, let v = from.object(forKey: p) else { return }
                closedAt.setObject(NSNumber(value: CACurrentMediaTime()), forKey: v)
            }
        }
    }
    /// A click on its own button: the popover closes on the press, so the release must not open it again.
    static func justClosed(_ v: NSView) -> Bool { closedAt.object(forKey: v).map { CACurrentMediaTime() - $0.doubleValue < 0.12 } ?? false }
}

// MARK: - prefs

/// [akdecks] Perform's remembered layout toggles (deck rows "more", FX strip open). Written to `FastPrefs` (a write to
/// `UserDefaults.standard` re-evaluates every `@AppStorage` view in the window); observable, so AppKit views follow
/// with `PKObservation`. A change of the old standard key (an older build, a test's defaults) is adopted.
@MainActor @Observable final class PKPrefs {
    static let shared = PKPrefs()
    static let moreKey = "perform.more", fxOpenKey = "perform.fx.open", sideKey = "perform.side", samplerKey = "perform.sampler"

    var more: Bool { didSet { if more != oldValue { FastPrefs.store.set(more, forKey: Self.moreKey) } } }
    var fxOpen: Bool { didSet { if fxOpen != oldValue { FastPrefs.store.set(fxOpen, forKey: Self.fxOpenKey) } } }
    /// [sampler] The sampler strip shown (hidden until asked for).
    var sampler: Bool { didSet { if sampler != oldValue { FastPrefs.store.set(sampler, forKey: Self.samplerKey) } } }
    /// [aklower] The playlists list shown (Perform's lower area).
    var side: Bool { didSet { if side != oldValue { FastPrefs.store.set(side, forKey: Self.sideKey) } } }
    @ObservationIgnored private var seen: [String: NSObject?] = [:]

    private static var keys: [String] { [moreKey, fxOpenKey, sideKey, samplerKey] }

    private init() {
        func read(_ k: String) -> Bool { (FastPrefs.store.object(forKey: k) as? Bool) ?? (UserDefaults.standard.object(forKey: k) as? Bool) ?? true }
        more = read(Self.moreKey)
        fxOpen = read(Self.fxOpenKey)
        side = read(Self.sideKey)
        sampler = (FastPrefs.store.object(forKey: Self.samplerKey) as? Bool) ?? (UserDefaults.standard.object(forKey: Self.samplerKey) as? Bool) ?? false
        for k in Self.keys { seen[k] = UserDefaults.standard.object(forKey: k) as? NSObject }
        NotificationCenter.default.addObserver(forName: UserDefaults.didChangeNotification, object: UserDefaults.standard, queue: nil) { _ in
            if Thread.isMainThread { MainActor.assumeIsolated { PKPrefs.shared.adoptStandard() } }
            else { DispatchQueue.main.async { MainActor.assumeIsolated { PKPrefs.shared.adoptStandard() } } }
        }
    }

    /// A write of the old standard key (tests, UILint states, snapshot flags) still wins.
    func adoptStandard() {
        for k in Self.keys {
            let o = UserDefaults.standard.object(forKey: k) as? NSObject
            guard o != seen[k] ?? nil else { continue }
            seen[k] = o
            switch k {
            case Self.moreKey: let b = (o as? Bool) ?? true; if more != b { more = b }
            case Self.fxOpenKey: let b = (o as? Bool) ?? true; if fxOpen != b { fxOpen = b }
            case Self.samplerKey: let b = (o as? Bool) ?? false; if sampler != b { sampler = b }
            case Self.sideKey: let b = (o as? Bool) ?? true; if side != b { side = b }
            default: break
            }
        }
    }

    /// Tests (UIQAState.reset): back to the standard values.
    func reload() {
        for k in Self.keys { seen[k] = NSObject() }   // a sentinel: every key is re-read
        adoptStandard()
    }
}
