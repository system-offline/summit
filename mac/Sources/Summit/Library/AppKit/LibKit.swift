import AppKit
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [aklib] AppKit pieces for the Library / Liked screen: the SwiftUI components' look (FlatButton, IconButton, TabButton,
// Segmented, EmptyState, Hairline) drawn by plain views with fixed sizes computed arithmetically (cached text widths,
// RailText). Nothing reports an intrinsic size, so a changed label lays out only its own row.

/// A flipped container with no intrinsic size.
class LKView: NSView {
    override init(frame: NSRect) { super.init(frame: frame); wantsLayer = true }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}
    private static let baseDrawIMP = NSView.instanceMethod(for: #selector(NSView.draw(_:)))
    private static var drawsCache: [ObjectIdentifier: Bool] = [:]
    private var hasCustomDraw: Bool {
        let k = ObjectIdentifier(type(of: self))
        if let b = Self.drawsCache[k] { return b }
        let b = type(of: self).instanceMethod(for: #selector(NSView.draw(_:))) != Self.baseDrawIMP
        Self.drawsCache[k] = b
        return b
    }
    override func setFrameSize(_ s: NSSize) {
        let changed = s != frame.size
        super.setFrameSize(s)
        if changed, layerContentsRedrawPolicy == .onSetNeedsDisplay, hasCustomDraw { needsDisplay = true }
    }
    override func viewDidUnhide() {
        super.viewDidUnhide()
        if layerContentsRedrawPolicy == .onSetNeedsDisplay, hasCustomDraw, !bounds.isEmpty { needsDisplay = true }
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, layerContentsRedrawPolicy == .onSetNeedsDisplay, hasCustomDraw, !bounds.isEmpty { needsDisplay = true }
    }
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        if layerContentsRedrawPolicy == .onSetNeedsDisplay, hasCustomDraw, !bounds.isEmpty { needsDisplay = true }
    }
}

/// `Hairline()`: 1 px (one device pixel) line.
final class LKHairline: NSView {
    init(_ color: NSColor = NSTokens.line) {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = color.cgColor
    }
    required init?(coder: NSCoder) { fatalError() }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    var thickness: CGFloat { 1 / max(1, window?.backingScaleFactor ?? 2) }
}

/// A one-line label with no intrinsic size; drawn text set as an attributed string.
final class LKLabel: NSTextField {
    override init(frame: NSRect) {
        super.init(frame: frame)
        isBezeled = false; isBordered = false; drawsBackground = false; isEditable = false; isSelectable = false
        lineBreakMode = .byTruncatingTail
        maximumNumberOfLines = 1
        cell?.truncatesLastVisibleLine = true
        cell?.wraps = false
        allowsDefaultTighteningForTruncation = false
    }
    required init?(coder: NSCoder) { fatalError() }
    convenience init(_ a: NSAttributedString) { self.init(frame: .zero); attributedStringValue = a }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}
    override var allowsVibrancy: Bool { false }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    func set(_ a: NSAttributedString) { if attributedStringValue != a { attributedStringValue = a } }
    /// One line of `font`, vertically centred in `r`.
    func place(in r: NSRect, font: NSFont) {
        let h = FastLabel.lineHeight(font)
        let f = frame(forAlignmentRect: NSRect(x: r.minX, y: (r.midY - h / 2).rounded(), width: max(0, r.width), height: h))
        if frame != f { frame = f }
    }
}

@MainActor enum LKText {
    static func label(_ s: String, _ size: CGFloat, _ color: NSColor, tracking: CGFloat, upper: Bool = true) -> NSAttributedString {
        RailText.attr(s, RailText.label(size), color, tracking: tracking, upper: upper)
    }
    /// Width as SwiftUI lays out `Text(s).tracking(k)`: with the kern after the last glyph.
    static func width(_ s: String, _ size: CGFloat, tracking: CGFloat, upper: Bool = true) -> CGFloat {
        RailText.width(s, RailText.label(size), tracking: tracking, upper: upper) + (s.isEmpty ? 0 : tracking)
    }
    /// Inter with tabular digits (`Typo.mono` = Inter `.monospacedDigit()`).
    static func tabular(_ size: CGFloat) -> NSFont {
        if let f = tabFonts[size] { return f }
        let base = RailText.body(size)
        let d = base.fontDescriptor.addingAttributes([.featureSettings: [[NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
                                                                          NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector]]])
        let f = NSFont(descriptor: d, size: size) ?? base
        tabFonts[size] = f
        return f
    }
    private static var tabFonts: [CGFloat: NSFont] = [:]
    static func body(_ s: String, _ size: CGFloat, _ color: NSColor) -> NSAttributedString {
        NSAttributedString(string: s, attributes: [.font: RailText.body(size), .foregroundColor: color])
    }
    static func mono(_ s: String, _ size: CGFloat, _ color: NSColor) -> NSAttributedString {
        NSAttributedString(string: s, attributes: [.font: tabular(size), .foregroundColor: color])
    }
    static func symbol(_ name: String, _ size: CGFloat, _ weight: NSFont.Weight) -> NSImage? {
        let k = "\(name)|\(size)|\(weight.rawValue)"
        if let i = symbols[k] { return i }
        let i = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: size, weight: weight))
        symbols[k] = i
        return i
    }
    private static var symbols: [String: NSImage?] = [:]
}

/// Base for the clickable pieces: hover tracking, press, enabled, tooltip, accessibility as a button.
class LKControl: LKView {
    var action: () -> Void = {}
    var isEnabled = true { didSet { if isEnabled != oldValue { needsDisplay = true; alphaValue = isEnabled ? 1 : dimmed } } }
    var dimmed: CGFloat { 0.4 }
    private(set) var hover = false
    private(set) var pressed = false
    var title = "" { didSet { if title != oldValue { setAccessibilityLabel(title.isEmpty ? toolTip : title) } } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self))
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func mouseEntered(with e: NSEvent) { hover = true; needsDisplay = true }
    override func mouseExited(with e: NSEvent) { hover = false; needsDisplay = true }
    override func mouseDown(with e: NSEvent) {
        guard isEnabled else { return }
        pressed = true; needsDisplay = true
    }
    override func mouseUp(with e: NSEvent) {
        guard pressed else { return }
        pressed = false; needsDisplay = true
        if bounds.contains(convert(e.locationInWindow, from: nil)) { action() }
    }
    override func accessibilityPerformPress() -> Bool { guard isEnabled else { return false }; action(); return true }
    override func isAccessibilityEnabled() -> Bool { isEnabled }
    func tip(_ s: String?) { if toolTip != s { toolTip = s; if title.isEmpty { setAccessibilityLabel(s) } } }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

/// `FlatButton` / `FlatButtonStyle`: outline / primary / ghost, compact, optional SF Symbol.
final class LKButton: LKControl {
    var kind: FlatKind = .outline { didSet { needsDisplay = true } }
    var active = false { didSet { if active != oldValue { needsDisplay = true } } }
    var compact = false
    var icon: String?
    /// Text after the title (FlatButton has none; the tag filter button's count + chevron).
    var trailing: NSAttributedString?
    var chevron = false

    init(_ title: String, icon: String? = nil, kind: FlatKind = .outline, compact: Bool = false) {
        super.init(frame: .zero)
        self.kind = kind; self.compact = compact; self.icon = icon
        self.title = title
        setAccessibilityLabel(title)
    }
    required init?(coder: NSCoder) { fatalError() }

    private var fontSize: CGFloat { compact ? 10 : 11 }
    private var tracking: CGFloat { compact ? 1.0 : 1.6 }
    private var iconSize: CGFloat { compact ? 9 : 10.5 }
    var height: CGFloat { compact ? 22 : 28 }
    /// The width it draws at (fixedSize).
    var width: CGFloat {
        var w: CGFloat = 0
        var parts = 0
        if let icon { w += LKText.symbol(icon, iconSize, .semibold)?.size.width ?? iconSize; parts += 1 }
        if !title.isEmpty { w += LKText.width(title, fontSize, tracking: tracking); parts += 1 }
        if let trailing { w += trailing.size().width.rounded(.up); parts += 1 }
        if chevron { w += LKText.symbol("chevron.down", 7.5, .bold)?.size.width ?? 8; parts += 1 }
        w += CGFloat(max(0, parts - 1)) * (trailing != nil || chevron ? 5 : 6)
        return (w + (compact ? 16 : 24)).rounded(.up)
    }

    private var fg: NSColor {
        switch kind {
        case .primary: return .white
        case .danger: return NSColor(Tokens.danger)
        case .ghost: return active || hover ? NSTokens.hi : NSTokens.muted
        case .outline: return active || hover ? NSTokens.hi : NSTokens.tube
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        let r = bounds.insetBy(dx: 0.5, dy: 0.5)
        let path = NSBezierPath(roundedRect: r, xRadius: Tokens.radius, yRadius: Tokens.radius)
        let h = hover && isEnabled, p = pressed
        let fill: NSColor? = {
            switch kind {
            case .primary: return NSTokens.cobaltFill.withAlphaComponent(p ? 0.78 : h ? 0.90 : 1)
            case .danger: return h || p ? NSColor(Tokens.danger).withAlphaComponent(0.2) : nil
            case .ghost: return p ? NSColor(Tokens.tint(0.1)) : h ? NSColor(Tokens.tint(0.06)) : nil
            case .outline:
                if active { return p ? NSTokens.cobaltFill.withAlphaComponent(0.32) : NSTokens.cobaltWash }
                return p ? NSTokens.tube.withAlphaComponent(0.16) : h ? NSTokens.tube.withAlphaComponent(0.1) : nil
            }
        }()
        if let fill { fill.setFill(); path.fill() }
        let border: NSColor? = {
            switch kind {
            case .primary, .ghost: return nil
            case .danger: return NSColor(Tokens.danger).withAlphaComponent(0.6)
            case .outline: return active ? NSTokens.cobaltText : NSTokens.tube.withAlphaComponent(h ? 0.6 : 0.32)
            }
        }()
        if let border { border.setStroke(); path.lineWidth = 1; path.stroke() }
        let color = fg
        var x = (bounds.width - (width - (compact ? 16 : 24))) / 2
        let gap: CGFloat = trailing != nil || chevron ? 5 : 6
        if let icon, let img = LKText.symbol(icon, iconSize, .semibold) {
            let s = img.size
            tinted(img, color).draw(in: NSRect(x: x, y: (bounds.height - s.height) / 2, width: s.width, height: s.height))
            x += s.width + gap
        }
        if !title.isEmpty {
            let a = LKText.label(title, fontSize, color, tracking: tracking)
            let sz = a.size()
            a.draw(at: NSPoint(x: x, y: ((bounds.height - sz.height) / 2).rounded()))
            x += LKText.width(title, fontSize, tracking: tracking) + gap
        }
        if let trailing {
            let sz = trailing.size()
            trailing.draw(at: NSPoint(x: x, y: ((bounds.height - sz.height) / 2).rounded()))
            x += sz.width.rounded(.up) + gap
        }
        if chevron, let img = LKText.symbol("chevron.down", 7.5, .bold) {
            let s = img.size
            tinted(img, color.withAlphaComponent(0.7)).draw(in: NSRect(x: x, y: (bounds.height - s.height) / 2, width: s.width, height: s.height))
        }
    }
}

/// An SF Symbol tinted (symbol images draw black in a plain draw()), rasterized once per colour. For kept images only
/// (`LKText.symbol`, statics): the cache knows them by identity.
@MainActor func tinted(_ img: NSImage, _ color: NSColor) -> NSImage { PKDraw.tinted(img, color) }

/// `IconButton`: borderless symbol, hover brightens with a faint fill, `active` sign-blue.
final class LKIconButton: LKControl {
    let symbol: String
    let size: CGFloat
    var active = false { didSet { if active != oldValue { needsDisplay = true } } }
    override var dimmed: CGFloat { 0.35 }
    init(_ symbol: String, size: CGFloat = 13, help: String? = nil) {
        self.symbol = symbol; self.size = size
        super.init(frame: NSRect(x: 0, y: 0, width: size + 16, height: size + 14))
        tip(help)
    }
    required init?(coder: NSCoder) { fatalError() }
    var side: NSSize { NSSize(width: size + 16, height: size + 14) }
    override func draw(_ dirtyRect: NSRect) {
        if hover && isEnabled {
            NSColor(Tokens.tint(0.06)).setFill()
            NSBezierPath(roundedRect: bounds, xRadius: Tokens.radius, yRadius: Tokens.radius).fill()
        }
        guard let img = LKText.symbol(symbol, size, .medium) else { return }
        let s = img.size
        tinted(img, active ? NSTokens.sign : hover ? NSTokens.hi : NSTokens.muted)
            .draw(in: NSRect(x: (bounds.width - s.width) / 2, y: (bounds.height - s.height) / 2, width: s.width, height: s.height))
    }
}

/// The Library header's `TabButton`: uppercase label + count, sign-blue underline (with glow) when on.
final class LKTab: LKControl {
    var count = 0 { didSet { if count != oldValue { needsDisplay = true } } }
    var showCount = true { didSet { if showCount != oldValue { needsDisplay = true } } }
    var on = false { didSet { if on != oldValue { needsDisplay = true; underline.isHidden = !on; setAccessibilityValue(on ? "selected" : nil) } } }
    private let underline = CALayer()
    /// Drop target (Liked: drop tracks to like them).
    var onDropIDs: (([String]) -> Void)? { didSet { registerForDraggedTypes(onDropIDs == nil ? [] : [TrackDrag.pasteboardType]) } }

    init(_ title: String) {
        super.init(frame: .zero)
        self.title = title
        setAccessibilityLabel(title)
        underline.backgroundColor = NSTokens.sign.cgColor
        underline.shadowColor = NSTokens.sign.cgColor
        underline.shadowOpacity = 1
        underline.shadowRadius = 4
        underline.shadowOffset = .zero
        underline.isHidden = true
        layer?.addSublayer(underline)
    }
    required init?(coder: NSCoder) { fatalError() }
    private var countText: String { count.formatted() }
    var width: CGFloat {
        var w = LKText.width(title, 11.5, tracking: 1.4)
        if showCount { w += 6 + LKText.mono(countText, 10.5, .white).size().width.rounded(.up) }
        return w + 20
    }
    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        underline.frame = CGRect(x: 0, y: bounds.height - 2, width: bounds.width, height: 2)
        CATransaction.commit()
    }
    override func draw(_ dirtyRect: NSRect) {
        let color = on ? NSTokens.hi : hover ? NSTokens.text : NSTokens.muted
        let a = LKText.label(title, 11.5, color, tracking: 1.4)
        let sz = a.size()
        a.draw(at: NSPoint(x: 10, y: ((bounds.height - sz.height) / 2).rounded()))
        guard showCount else { return }
        let c = LKText.mono(countText, 10.5, on ? NSTokens.tube : NSTokens.faint)
        let cs = c.size()
        c.draw(at: NSPoint(x: 10 + LKText.width(title, 11.5, tracking: 1.4) + 6, y: ((bounds.height - cs.height) / 2).rounded() + 0.5))
    }
    // Drop (Liked).
    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        onDropIDs != nil && !TrackDrag.ids(from: sender.draggingPasteboard).isEmpty ? .copy : []
    }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let ids = TrackDrag.ids(from: sender.draggingPasteboard)
        guard let d = onDropIDs, !ids.isEmpty else { return false }
        d(ids)
        return true
    }
}

/// `Segmented(…, compact: true)`.
final class LKSegmented<T: Hashable>: LKView {
    var options: [(T, String)] = [] { didSet { needsDisplay = true; rebuildAX() } }
    var selection: T? { didSet { if selection != oldValue { needsDisplay = true; rebuildAX() } } }
    var onSelect: (T) -> Void = { _ in }
    private let size: CGFloat = 10, pad: CGFloat = 8, h: CGFloat = 22

    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        setAccessibilityElement(true)
        setAccessibilityRole(.radioGroup)
    }
    required init?(coder: NSCoder) { fatalError() }
    private func segWidth(_ s: String) -> CGFloat { LKText.width(s, size, tracking: 1.2) + 2 * pad }
    var width: CGFloat { options.reduce(0) { $0 + segWidth($1.1) } }
    var height: CGFloat { h }

    private func rects() -> [NSRect] {
        var x: CGFloat = 0
        return options.map { o in let w = segWidth(o.1); defer { x += w }; return NSRect(x: x, y: 0, width: w, height: h) }
    }
    var segmentCenters: [CGFloat] { rects().map(\.midX) }
    override func draw(_ dirtyRect: NSRect) {
        let clip = NSBezierPath(roundedRect: bounds, xRadius: Tokens.radius, yRadius: Tokens.radius)
        NSGraphicsContext.saveGraphicsState()
        clip.addClip()
        let rs = rects()
        for (k, o) in options.enumerated() {
            let r = rs[k], on = o.0 == selection
            if on {
                NSTokens.sign.withAlphaComponent(0.24).setFill(); r.fill()
                NSTokens.sign.setStroke()
                let b = NSBezierPath(rect: r.insetBy(dx: 0.5, dy: 0.5)); b.lineWidth = 1; b.stroke()
            }
            let a = LKText.label(o.1, size, on ? NSTokens.hi : NSTokens.muted, tracking: 1.2)
            let sz = a.size()
            a.draw(at: NSPoint(x: r.minX + pad, y: ((h - sz.height) / 2).rounded()))
            if k < options.count - 1 && options[k + 1].0 != selection && !on {
                NSTokens.line.setFill()
                NSRect(x: r.maxX - 0.5, y: (h - 12) / 2, width: 1, height: 12).fill()
            }
        }
        NSGraphicsContext.restoreGraphicsState()
        NSTokens.line.setStroke()
        let border = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius, yRadius: Tokens.radius)
        border.lineWidth = 1; border.stroke()
    }
    override func mouseDown(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        guard let k = rects().firstIndex(where: { $0.contains(p) }) else { return }
        let v = options[k].0
        if v != selection { selection = v; onSelect(v) }
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    private var axKids: [NSAccessibilityElement] = []
    private func rebuildAX() {
        let rs = rects()
        axKids = options.enumerated().map { k, o in
            let el = LKSegmentAX(parent: self, index: k)
            el.setAccessibilityRole(.radioButton)
            el.setAccessibilityLabel(o.1)
            el.setAccessibilityValue(o.0 == selection ? 1 : 0)
            el.setAccessibilityFrameInParentSpace(rs[k])
            el.setAccessibilityParent(self)
            return el
        }
        setAccessibilityChildren(axKids)
    }
    fileprivate func press(_ k: Int) {
        guard options.indices.contains(k) else { return }
        let v = options[k].0
        if v != selection { selection = v; onSelect(v) }
    }
}

/// A row of choices in one view: where each one's middle is (the lag test clicks every one).
@MainActor protocol SegmentedChoices: NSView { var segmentCenters: [CGFloat] { get } }
extension LKSegmented: SegmentedChoices {}
extension PKSegmented: SegmentedChoices {}
extension LSegmented: SegmentedChoices { var segmentCenters: [CGFloat] { cells.map { $0.0 + $0.1 / 2 } } }

private final class LKSegmentAX: NSAccessibilityElement {
    weak var owner: NSView?
    let index: Int
    init(parent: NSView, index: Int) { owner = parent; self.index = index; super.init() }
    override func accessibilityPerformPress() -> Bool {
        MainActor.assumeIsolated {
            if let s = owner as? LKSegmented<BrowseModel.SongSort> { s.press(index) }
        }
        return true
    }
}

/// `EmptyState`: symbol, uppercase title, message, optional primary action. Centred in its bounds.
final class LKEmptyState: LKView {
    private let icon = NSImageView()
    private let titleLabel = LKLabel()
    private let message = NSTextField(wrappingLabelWithString: "")
    private let button = LKButton("", kind: .primary)
    private var hasAction = false
    private var msgHeights: [CGFloat: CGFloat] = [:]

    override init(frame: NSRect) {
        super.init(frame: frame)
        icon.contentTintColor = NSTokens.sign
        icon.wantsLayer = true
        icon.shadow = { let s = NSShadow(); s.shadowColor = NSTokens.sign.withAlphaComponent(0.6); s.shadowBlurRadius = 10; return s }()
        message.alignment = .center
        message.isSelectable = false
        message.drawsBackground = false
        [icon, titleLabel, message, button].forEach(addSubview)
        titleLabel.alignment = .center
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(_ title: String, symbol: String, message m: String, actionTitle: String?, action: (() -> Void)?) {
        icon.image = LKText.symbol(symbol, 26, .light)
        titleLabel.set(LKText.label(title, 13, NSTokens.tube, tracking: 1.6))
        titleLabel.setAccessibilityLabel(title)
        let p = NSMutableParagraphStyle(); p.alignment = .center; p.maximumLineHeight = 13; p.minimumLineHeight = 13   // [aksearch] SwiftUI's line height for Inter 12.5
        // A real NSString (one copy): measuring a bridged Swift string walked its UTF-16 view per run (~35 ms).
        let ns = NSString(string: m)
        message.attributedStringValue = NSAttributedString(string: ns as String, attributes: [.font: Typo.nsBody(12.5), .foregroundColor: NSTokens.muted, .paragraphStyle: p])   // [aksearch] Typo.body's font (RailText.body is ~5 % wider)
        msgHeights = [:]
        message.isHidden = m.isEmpty
        hasAction = actionTitle != nil && action != nil
        button.isHidden = !hasAction
        button.title = actionTitle ?? ""
        button.action = action ?? {}
        needsLayout = true
        needsDisplay = true
        button.needsDisplay = true
    }

    override func layout() {
        super.layout()
        let w = bounds.width
        let isz = icon.image?.size ?? NSSize(width: 26, height: 26)
        let titleH = FastLabel.lineHeight(RailText.label(13))
        let msgW = min(380, max(0, w - 64))
        let msgH: CGFloat
        if message.isHidden { msgH = 0 } else if let h = msgHeights[msgW] { msgH = h } else {
            msgH = ceil(message.attributedStringValue.boundingRect(with: NSSize(width: msgW, height: 1000), options: [.usesLineFragmentOrigin]).height) + 2
            msgHeights[msgW] = msgH
        }
        let btnH: CGFloat = hasAction ? 28 + 4 : 0
        let gaps = 12 * CGFloat(1 + (message.isHidden ? 0 : 1) + (hasAction ? 1 : 0))
        let total = isz.height + titleH + msgH + btnH + gaps
        var y = ((bounds.height - total) / 2).rounded()
        icon.frame = NSRect(x: (w - isz.width) / 2, y: y, width: isz.width, height: isz.height); y += isz.height + 12
        // [aksearch] Centred by the text's measured width (the label draws left-aligned); the frame gets spare room on
        // the right so the label never truncates.
        let tw = titleLabel.attributedStringValue.size().width.rounded(.up)
        let tx = max(16, ((w - tw) / 2).rounded())
        titleLabel.place(in: NSRect(x: tx, y: y, width: max(0, w - 16 - tx), height: titleH), font: RailText.label(13)); y += titleH + 12
        if !message.isHidden { message.frame = NSRect(x: (w - msgW) / 2, y: y, width: msgW, height: msgH); y += msgH + 12 }
        if hasAction {
            let bw = button.width
            button.frame = NSRect(x: ((w - bw) / 2).rounded(), y: y + 4, width: bw, height: 28)
        }
    }
}

/// A SwiftUI island for a low-frequency piece not converted yet (tag chips, group strip, tag panel, Artists): its own
/// hosting view with the shell's environment; it never sizes the window.
final class LKIsland: KeptHostingView {
    convenience init<V: View>(_ model: AppModel, _ view: V, state: LKIslandState) {
        self.init(rootView: AnyView(LKIslandRoot(state: state, content: AnyView(view)).modifier(ShellEnvironment(model: model, router: model.router))))
        sizingOptions = []
    }
}

/// Whether the islands' screen is shown: a hidden screen's islands report no UIQA anchors (like KeptRoot).
@MainActor final class LKIslandState {
    let kept: KeptScreenState = { let k = KeptScreenState(); k.active = false; return k }()
    var shown: Bool { get { kept.active } set { if kept.active != newValue { kept.active = newValue } } }
}

private struct LKIslandRoot: View {
    let state: LKIslandState
    let content: AnyView
    var body: some View {
        content
            .environment(\.keptScreen, state.kept)   // [r34] a constant object (see KeepAlive.swift)
    }
}

/// [aklib] Make a hidden table ready to show: lay it out, make the visible rows' row and cell views and draw them into
/// their layers, so its first show creates and draws nothing.
@MainActor enum LKWarm {
    static func table(_ scroll: NSScrollView) {
        guard let tv = scroll.documentView as? NSTableView else { return }
        let wasHidden = scroll.isHidden
        if wasHidden { scroll.isHidden = false }   // a hidden scroll view reports no visible rows
        defer { if wasHidden { scroll.isHidden = true } }
        scroll.layoutSubtreeIfNeeded()
        let vis = tv.rows(in: tv.visibleRect)
        guard vis.length > 0 else { return }
        for r in vis.location..<(vis.location + vis.length) {
            let rv = tv.rowView(atRow: r, makeIfNecessary: true)
            for c in 0..<tv.numberOfColumns { _ = tv.view(atColumn: c, row: r, makeIfNecessary: true) }
            rv?.layoutSubtreeIfNeeded()
            rv?.layer?.setNeedsDisplay()
            rv?.layer?.displayIfNeeded()
        }
        tv.headerView?.layer?.displayIfNeeded()
    }
    /// [aklight] `table` a few rows per call (each call a Prewarm step under 4 ms), for a table built ahead veiled (soft
    /// hide): visible, so the rows it makes stay. The scroll view is grown to its full height `full` a few rows at a time (a visible table makes every row in its
    /// visible rect at its next layout): start it at height 0 (`shrink`).
    static func shrink(_ scroll: NSScrollView) -> CGFloat {
        let h = scroll.frame.height
        scroll.setFrameSize(NSSize(width: scroll.frame.width, height: 0))
        return h
    }
    /// Rows from `from`, at most `count`; the next row, or nil when the visible rows are all made (full height back).
    static func tableRows(_ scroll: NSScrollView, full: CGFloat, from: Int, count: Int = 2) -> Int? {   // [margins] 2 (4 rows: ~3 ms)
        guard let tv = scroll.documentView as? NSTableView, !scroll.isHidden else { scroll.setFrameSize(NSSize(width: scroll.frame.width, height: full)); return nil }
        let top = (scroll.contentInsets.top + (tv.headerView?.frame.height ?? 0))
        let rowsH = from + count < tv.numberOfRows ? tv.rect(ofRow: from + count - 1).maxY : .greatestFiniteMagnitude
        let h = min(full, top + rowsH)
        if scroll.frame.height < h { scroll.setFrameSize(NSSize(width: scroll.frame.width, height: h)) }   // only grows (a relayout may have given it its height)
        scroll.layoutSubtreeIfNeeded()
        let vis = tv.rows(in: tv.visibleRect)
        let end = vis.location + vis.length
        let start = max(from, vis.location)
        guard start < end else { scroll.setFrameSize(NSSize(width: scroll.frame.width, height: full)); tv.headerView?.layer?.displayIfNeeded(); return nil }
        for r in start..<min(end, start + count) {
            let rv = tv.rowView(atRow: r, makeIfNecessary: true)
            for c in 0..<tv.numberOfColumns { _ = tv.view(atColumn: c, row: r, makeIfNecessary: true) }
            rv?.layoutSubtreeIfNeeded()
            rv?.layer?.setNeedsDisplay()
            rv?.layer?.displayIfNeeded()
        }
        if scroll.frame.height < full { return start + count }
        tv.headerView?.layer?.displayIfNeeded()
        return start + count < end ? start + count : nil
    }
}
