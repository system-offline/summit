import AppKit
import SummitKit
import SummitUI

// [akdecks] The Controllers screen in AppKit (user decision 2026-12-20: the hot UI is AppKit; look and behaviour
// identical to the SwiftUI `CtlScreen` it replaces, which stays for before / after comparisons: AKCTL_LEGACY=1).
// Small pieces shared by its parts: SwiftUI `labelStyle` captions, wrapping text, a vertical stacker.

@MainActor enum CK {
    /// `Typo.mono(size)`: Inter with monospaced digits, at SwiftUI's whole-point size.
    static func mono(_ s: CGFloat) -> NSFont {
        let s = PKFont.ui(s)
        if let f = monos[s] { return f }
        let f = Typo.nsMono(s); monos[s] = f; return f
    }
    private static var monos: [CGFloat: NSFont] = [:]
    /// `Text(s).labelStyle(size, color:)`: Exo 2 semibold, upper case, tracking 1.4.
    static func caps(_ s: String, _ size: CGFloat, _ color: NSColor? = nil) -> PKLabel {
        PKLabel(s.uppercased(), font: PKFont.label(size), color: color ?? PKColor.muted, kern: 1.4)
    }
    static func text(_ s: String, _ f: NSFont, _ c: NSColor) -> PKLabel {
        let l = PKLabel(s, font: f, color: c)
        l.truncates = true
        return l
    }
    /// SwiftUI's placement of a Text whose glyphs sit on a shared first baseline `b` (HStack(alignment: .firstTextBaseline)).
    static func baselineTop(_ f: NSFont, baseline b: CGFloat) -> CGFloat {
        let h = PKFont.lineHeight(f)
        return b - ((h - (f.ascender - f.descender)) / 2 + f.ascender)
    }
    static func baseline(_ f: NSFont, top: CGFloat) -> CGFloat {
        let h = PKFont.lineHeight(f)
        return top + (h - (f.ascender - f.descender)) / 2 + f.ascender
    }
    /// One text line, truncated to `rect`'s width, vertically centred in it.
    static func draw(_ s: String, _ f: NSFont, _ c: NSColor, kern: CGFloat = 0, in r: CGRect) {
        let a = NSAttributedString(string: s, attributes: PKFont.attrs(f, kern: kern, color: c, truncate: true))
        let h = PKFont.lineHeight(f)
        a.draw(with: CGRect(x: r.minX, y: (r.midY - h / 2).rounded(.toNearestOrEven), width: max(0, r.width), height: h),
               options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
    }
}

extension PKLabel {
    /// Puts the label's SwiftUI text box at (x, y), at most `maxWidth` wide; returns the box.
    @discardableResult func put(x: CGFloat, y: CGFloat, maxWidth: CGFloat = .greatestFiniteMagnitude) -> CGRect {
        let s = ideal
        let b = CGRect(x: x, y: y, width: min(s.width, max(0, maxWidth)), height: s.height)
        place(in: b)
        return b
    }
    /// Centred on `midY`.
    @discardableResult func put(x: CGFloat, midY: CGFloat, maxWidth: CGFloat = .greatestFiniteMagnitude) -> CGRect {
        put(x: x, y: (midY - ideal.height / 2), maxWidth: maxWidth)
    }
}

/// Text that wraps (`fixedSize(horizontal: false, vertical: true)`, or `lineLimit(n)`): measured for a width, cached.
@MainActor final class CKWrap: NSTextField {
    private var lines = 0
    private var cache: (s: String, w: CGFloat, h: CGFloat)?
    /// Clicks pass through unless selectable.
    convenience init(_ s: String, font: NSFont, color: NSColor, lines: Int = 0, selectable: Bool = false) {
        self.init(wrappingLabelWithString: s)
        self.font = font
        textColor = color
        self.lines = lines
        maximumNumberOfLines = lines
        isSelectable = selectable
        cell?.truncatesLastVisibleLine = lines > 0
        wantsLayer = true
    }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}
    override func hitTest(_ p: NSPoint) -> NSView? { isSelectable || toolTip != nil ? super.hitTest(p) : nil }

    func set(_ s: String, color: NSColor? = nil) {
        if s != stringValue { stringValue = s; cache = nil }
        if let color, color != textColor { textColor = color }
    }
    func height(for w: CGFloat) -> CGFloat {
        if let c = cache, c.s == stringValue, c.w == w { return c.h }
        var h = ceil(cell!.cellSize(forBounds: NSRect(x: 0, y: 0, width: w + 4, height: 100_000)).height)
        if lines > 0 { h = min(h, PKFont.lineHeight(font!) * CGFloat(lines)) }
        cache = (stringValue, w, h)
        return h
    }
    /// Places the text box at (x, y), `width` wide; returns its height.
    @discardableResult func put(x: CGFloat, y: CGFloat, width: CGFloat) -> CGFloat {
        let h = height(for: width)
        let r = CGRect(x: x - 2, y: y, width: width + 4, height: h)
        if frame != r { frame = r }
        return h
    }
}

/// A VStack's running y: `next(h)` gives an item's top and advances by its height plus the spacing.
struct CKStack {
    var y: CGFloat
    let spacing: CGFloat
    private var first = true
    init(y: CGFloat, spacing: CGFloat) { self.y = y; self.spacing = spacing }
    mutating func next(_ h: CGFloat) -> CGFloat {
        if !first { y += spacing }
        first = false
        let t = y
        y += h
        return t
    }
    /// The bottom of the last item.
    var bottom: CGFloat { y }
}

/// A flipped scroll document whose height its owner sets.
@MainActor class CKDocView: PKView {
    override var fittingSize: NSSize { bounds.size }
}

@MainActor enum CKScroll {
    static func make(_ doc: NSView) -> NSScrollView {
        let s = NSScrollView()
        s.drawsBackground = false
        s.borderType = .noBorder
        s.hasVerticalScroller = true
        s.hasHorizontalScroller = false
        s.autohidesScrollers = true
        s.scrollerStyle = .overlay
        s.automaticallyAdjustsContentInsets = false
        s.documentView = doc
        s.contentView.drawsBackground = false
        return s
    }
}
