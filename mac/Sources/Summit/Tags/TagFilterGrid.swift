import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// [r33] The tag filter's tags, drawn by one AppKit view: as SwiftUI buttons (one each, a few hundred) the popover held
/// the main thread for 200 ms every time it opened. Click a tag: include, exclude, off. Same look.
struct TagFilterGrid: NSViewRepresentable {
    @Binding var filter: TrackFilter
    let store: TagStore
    static let maxHeight: CGFloat = 420

    func makeNSView(context: Context) -> NSScrollView {
        let v = NSScrollView()
        v.drawsBackground = false
        v.hasVerticalScroller = true
        v.scrollerStyle = .overlay
        v.documentView = TagFilterGridView()
        updateNSView(v, context: context)
        return v
    }
    func updateNSView(_ v: NSScrollView, context: Context) {
        guard let g = v.documentView as? TagFilterGridView else { return }
        g.toggle = { id in
            if filter.include.contains(id) { filter.include.remove(id); filter.exclude.insert(id) }
            else if filter.exclude.contains(id) { filter.exclude.remove(id) }
            else { filter.include.insert(id) }
        }
        g.set(store, include: filter.include, exclude: filter.exclude)
    }
    func sizeThatFits(_ p: ProposedViewSize, nsView v: NSScrollView, context: Context) -> CGSize? {
        guard let g = v.documentView as? TagFilterGridView else { return nil }
        let w = p.width.flatMap { $0.isFinite ? $0 : nil } ?? 440
        return CGSize(width: w, height: min(Self.maxHeight, g.fit(w)))
    }
}

@MainActor final class TagFilterGridView: NSView {
    struct Chip { var tag: TagInfo; var count: String; var frame: CGRect; var mark: CGFloat }
    var toggle: (Int) -> Void = { _ in }
    private(set) var chips: [Chip] = []
    private var heads: [(String, CGFloat)] = []
    private var groups: [(name: String, tags: [TagInfo])] = []
    private var counts: [Int: String] = [:]
    private var include: Set<Int> = [], exclude: Set<Int> = []
    private var revision = -1, laidFor: CGFloat = -1, hovered: Int?
    private static let headFont = PKFont.label(9.5), nameFont = PKFont.body(11.5), countFont = Typo.nsMono(9.5)
    private static let headHeight = PKFont.lineHeight(headFont)

    override var isFlipped: Bool { true }
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(_ s: TagStore, include i: Set<Int>, exclude x: Set<Int>) {
        if s.revision != revision {
            revision = s.revision
            groups = s.categories.map { ($0.name, s.tags(in: $0.id)) }.filter { !$0.1.isEmpty }
            counts = Dictionary(uniqueKeysWithValues: groups.flatMap(\.tags).map { ($0.id, s.count(of: $0.id).formatted()) })
        } else if i == include, x == exclude { return }
        include = i; exclude = x
        let w = laidFor
        laidFor = -1
        if w > 0 { setFrameSize(NSSize(width: w, height: fit(w))) }
        needsDisplay = true
    }

    /// Lays the tags out for a width; the height they take.
    @discardableResult func fit(_ w: CGFloat) -> CGFloat {
        if w != laidFor {
            laidFor = w
            let pad = Tokens.s3
            var y = pad
            chips = []; heads = []
            for (k, g) in groups.enumerated() {
                if k > 0 { y += Tokens.s3 }
                heads.append((g.name.uppercased(), y))
                y += Self.headHeight + 4
                var x = pad
                for t in g.tags {
                    let n = counts[t.id] ?? "0", mark: CGFloat = include.contains(t.id) || exclude.contains(t.id) ? 14 : 0
                    let cw = min(ceil(12 + mark + PKFont.width(t.name, Self.nameFont) + 4 + PKFont.width(n, Self.countFont)), w - 2 * pad)
                    if x > pad, x + cw > w - pad { x = pad; y += 26 }
                    chips.append(Chip(tag: t, count: n, frame: CGRect(x: x, y: y, width: cw, height: 22), mark: mark))
                    x += cw + 4
                }
                y += 22
            }
            total = y + pad
        }
        if frame.size != NSSize(width: w, height: total) { setFrameSize(NSSize(width: w, height: total)) }
        return total
    }
    private var total: CGFloat = 0

    override func draw(_ dirty: NSRect) {
        for (name, y) in heads where dirty.intersects(CGRect(x: 0, y: y, width: bounds.width, height: Self.headHeight)) {
            PKDraw.text(name, Self.headFont, color: PKColor.faint, kern: 1.4, x: Tokens.s3, midY: y + Self.headHeight / 2)
        }
        for c in chips where dirty.intersects(c.frame) {
            let inc = include.contains(c.tag.id), exc = exclude.contains(c.tag.id), f = c.frame
            (inc ? NSColor(Tokens.selection) : exc ? NSColor(Tokens.danger).withAlphaComponent(0.12) : NSTokens.hover).setFill()
            f.fill()
            let color = inc ? PKColor.hi : exc ? NSColor(Tokens.danger) : PKColor.muted
            if c.mark > 0 { PKDraw.symbol(inc ? "checkmark" : "minus.circle", inc ? 8 : 9, inc ? .bold : .semibold, color: color, center: CGPoint(x: f.minX + 11, y: f.midY)) }
            NSGraphicsContext.saveGraphicsState()
            f.insetBy(dx: 5, dy: 0).clip()
            PKDraw.text(c.tag.name, Self.nameFont, color: color, x: f.minX + 6 + c.mark, midY: f.midY)
            PKDraw.text(c.count, Self.countFont, color: PKColor.faint, x: f.maxX - 6 - PKFont.width(c.count, Self.countFont), midY: f.midY)
            NSGraphicsContext.restoreGraphicsState()
        }
    }

    // MARK: mouse

    private func chip(_ e: NSEvent) -> Int? {
        let p = convert(e.locationInWindow, from: nil)
        return chips.firstIndex { $0.frame.contains(p) }
    }
    private var pressed: Int?
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { pressed = chip(e).map { chips[$0].tag.id } }
    override func mouseUp(with e: NSEvent) {
        if let p = pressed, let k = chip(e), chips[k].tag.id == p { toggle(p) }
        pressed = nil
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        guard !trackingAreas.contains(where: { $0.owner === self }) else { return }
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self))
    }
    private func tip(_ t: TagInfo) -> String {
        include.contains(t.id) ? TagFilterS.not(t.name) : exclude.contains(t.id) ? TagFilterS.clear : t.name
    }
    override func mouseMoved(with e: NSEvent) {
        let k = chip(e)
        if k != hovered { hovered = k; toolTip = k.map { tip(chips[$0].tag) } }
    }
    override func mouseExited(with e: NSEvent) { hovered = nil; toolTip = nil }

    // MARK: accessibility: a button per tag

    override func accessibilityChildren() -> [Any]? {
        chips.map { c in
            let e = CKCellAX(), id = c.tag.id
            e.setAccessibilityParent(self)
            e.setAccessibilityRole(.button)
            e.setAccessibilityLabel("\(c.tag.name) \(c.count)")
            e.setAccessibilityValue(include.contains(id) ? TagFilterS.any : exclude.contains(id) ? TagFilterS.not(c.tag.name) : "")
            e.setAccessibilityFrameInParentSpace(NSRect(x: c.frame.minX, y: bounds.height - c.frame.maxY, width: c.frame.width, height: c.frame.height))
            e.press = { [weak self] in self?.toggle(id) }
            return e
        }
    }
}
