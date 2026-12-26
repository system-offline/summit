import AppKit
import SummitKit
import SummitUI

// [aklib] The tag filter's chip rows in AppKit (TrackFilterChips / TagGroupStrip's look): chips drawn in one view each,
// in a horizontal scroller; native pull-down for the Group-by category.

/// A flat chip: fill (hover / selection), text, then an optional count (faint, tabular) or ×.
final class LibChip: LKControl {
    var text = "" { didSet { if text != oldValue { title = text; needsDisplay = true } } }
    var count: String? { didSet { if count != oldValue { needsDisplay = true } } }
    var cross = false
    var color: NSColor = NSTokens.text { didSet { needsDisplay = true } }
    var on = false { didSet { if on != oldValue { needsDisplay = true; setAccessibilityValue(on ? "on" : "off") } } }
    var height: CGFloat = 20

    static let font = RailText.body(11)
    static let countFont = LKText.tabular(9.5)
    static let xmark = LKText.symbol("xmark", 7.5, .bold)

    var width: CGFloat {
        var w = 6 + ceil((text as NSString).size(withAttributes: [.font: Self.font]).width)
        if let count { w += 4 + ceil((count as NSString).size(withAttributes: [.font: Self.countFont]).width) }
        if cross { w += 4 + (Self.xmark?.size.width ?? 7) }
        return w + 6
    }
    override func draw(_ dirtyRect: NSRect) {
        let lit = on || cross
        (lit ? NSTokens.amethystWash : NSTokens.hover).setFill()
        bounds.fill()
        if hover && !lit { NSTokens.hover.setFill(); bounds.fill() }
        if lit {
            NSTokens.amethystText.withAlphaComponent(0.45).setStroke()
            let b = NSBezierPath(rect: bounds.insetBy(dx: 0.5, dy: 0.5)); b.lineWidth = 1; b.stroke()
        }
        let c = on ? NSTokens.hi : cross ? NSTokens.amethystText : color
        let t = NSAttributedString(string: text, attributes: [.font: Self.font, .foregroundColor: c])
        let ts = t.size()
        var x: CGFloat = 6
        t.draw(at: NSPoint(x: x, y: ((bounds.height - ts.height) / 2).rounded()))
        x += ceil(ts.width) + 4
        if let count {
            let n = NSAttributedString(string: count, attributes: [.font: Self.countFont, .foregroundColor: NSTokens.faint])
            let ns = n.size()
            n.draw(at: NSPoint(x: x, y: ((bounds.height - ns.height) / 2).rounded()))
        }
        if cross, let x0 = Self.xmark {
            let s = x0.size
            let tinted = Summit.tinted(x0, c.withAlphaComponent(0.7))
            tinted.draw(in: NSRect(x: x, y: ((bounds.height - s.height) / 2).rounded(), width: s.width, height: s.height))
        }
    }
}

/// A horizontal row of chips that scrolls sideways (no scroller shown).
final class LibChipRow: LKView {
    private let scroll = NSScrollView()
    private let doc = LKView()
    private(set) var chips: [NSView] = []
    var spacing: CGFloat = 6

    override init(frame: NSRect) {
        super.init(frame: frame)
        scroll.drawsBackground = false
        scroll.hasHorizontalScroller = false
        scroll.hasVerticalScroller = false
        scroll.horizontalScrollElasticity = .allowed
        scroll.verticalScrollElasticity = .none
        scroll.documentView = doc
        addSubview(scroll)
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Replace the row's views (reusing chips is not worth it: a handful, rebuilt only when the filter changes).
    func set(_ views: [NSView]) {
        chips.forEach { $0.removeFromSuperview() }
        chips = views
        views.forEach(doc.addSubview)
        needsLayout = true
    }
    override func layout() {
        super.layout()
        scroll.frame = bounds
        var x: CGFloat = 0
        for v in chips {
            let w = (v as? LibChip)?.width ?? v.frame.width
            let h = (v as? LibChip)?.height ?? v.frame.height
            v.frame = NSRect(x: x, y: ((bounds.height - h) / 2).rounded(), width: w, height: h)
            x += w + spacing
        }
        doc.frame = NSRect(x: 0, y: 0, width: max(bounds.width, x - spacing), height: bounds.height)
    }
}

/// `TrackFilterChips`: the active filters as removable chips, then Clear. 30 pt, 16 pt sides.
final class LibFilterChipsView: LKView {
    private let row = LibChipRow()
    private let clear = LKButton(TagFilterS.clear, kind: .ghost, compact: true)
    private var key: TrackFilter?

    override init(frame: NSRect) {
        super.init(frame: frame)
        row.spacing = 6
        addSubview(row); addSubview(clear)
        clear.uiAnchor("tagfilter.clear")
        clear.action = { let b = BrowseModel.shared; b.trackFilter = TrackFilter(mode: b.trackFilter.mode) }
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError() }

    func apply(_ f: TrackFilter, store s: TagStore) {
        guard f != key else { return }
        key = f
        var v: [NSView] = []
        func chip(_ t: String, _ c: NSColor, _ remove: @escaping (inout TrackFilter) -> Void) {
            let ch = LibChip()
            ch.text = t; ch.color = c; ch.cross = true
            ch.action = { remove(&BrowseModel.shared.trackFilter) }
            v.append(ch)
        }
        for id in f.include.sorted() { chip(s.tag(id)?.name ?? "?", NSTokens.text) { $0.include.remove(id) } }
        if f.include.count > 1 {
            let l = LKLabel(NSAttributedString(string: f.mode == .all ? TagFilterS.all : TagFilterS.any,
                                               attributes: [.font: RailText.label(9), .foregroundColor: NSTokens.faint]))
            l.frame.size = NSSize(width: ceil(l.attributedStringValue.size().width) + 2, height: 14)
            v.append(l)
        }
        for id in f.exclude.sorted() { chip(TagFilterS.not(s.tag(id)?.name ?? "?"), NSColor(Tokens.danger)) { $0.exclude.remove(id) } }
        if let b = f.bpm { chip(b.label, NSTokens.tube) { $0.bpm = nil } }
        if let g = f.group {
            chip(TagFilterS.group(f.groupCategory.flatMap { s.category($0)?.name } ?? "", g), NSColor(Tokens.cyan)) { $0.group = nil }
        }
        row.set(v)
    }
    override func layout() {
        super.layout()
        let cw = clear.width
        clear.frame = NSRect(x: bounds.width - 16 - cw, y: ((bounds.height - 22) / 2).rounded(), width: cw, height: 22)
        row.frame = NSRect(x: 16, y: 0, width: max(0, clear.frame.minX - 8 - 16), height: bounds.height)
    }
}

/// `TagGroupStrip`: "Group by: <category>" pull-down, then one chip per group (with its count); click one to show
/// only it. 32 pt, 16 pt sides.
final class LibGroupStripView: LKView {
    private let groupBy = LibLinkButton("", font: RailText.body(11))
    private let row = LibChipRow()
    private var key = ""

    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(groupBy); addSubview(row)
        groupBy.uiAnchor("lib.groupBy")
        groupBy.action = { [weak self] in self?.pickCategory() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private weak var store: TagStore?
    private func pickCategory() {
        guard let s = store else { return }
        let m = NSMenu()
        for c in s.categories {
            let i = NSMenuItem(title: c.name, action: #selector(pick(_:)), keyEquivalent: "")
            i.target = self; i.tag = c.id
            m.addItem(i)
        }
        m.popUp(positioning: nil, at: NSPoint(x: 0, y: groupBy.bounds.height + 2), in: groupBy)
    }
    @objc private func pick(_ i: NSMenuItem) { BrowseModel.shared.groupCategory = i.tag }

    func apply(library: LibraryStore, store s: TagStore) {
        store = s
        let b = BrowseModel.shared
        let cat = b.groupCat(s)
        let f = b.trackFilter
        let groups = cat.map { b.groupStrip(library, s, cat: $0) } ?? []
        let k = "\(cat ?? -1):\(s.revision):\(f.group ?? ""):\(f.groupCategory ?? -1):" + groups.prefix(60).map { "\($0.group.key)=\($0.count)" }.joined(separator: ",")
        guard k != key else { return }
        key = k
        groupBy.title = TagFilterS.groupBy + ": " + (cat.flatMap { s.category($0)?.name } ?? "—")
        groupBy.needsDisplay = true
        var v: [NSView] = []
        if let cat {
            for g in groups.prefix(60) {
                let ch = LibChip()
                ch.height = 22
                ch.text = g.group.label; ch.count = "\(g.count)"; ch.color = NSTokens.muted
                ch.on = f.group == g.group.key && f.groupCategory == cat
                let gk = g.group.key, on = ch.on
                ch.action = { var t = BrowseModel.shared.trackFilter; t.groupCategory = cat; t.group = on ? nil : gk; BrowseModel.shared.trackFilter = t }
                v.append(ch)
            }
        }
        row.set(v)
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let w = groupBy.width
        groupBy.frame = NSRect(x: 16, y: ((bounds.height - 22) / 2).rounded(), width: w, height: 22)
        let x = groupBy.frame.maxX + 8
        row.frame = NSRect(x: x, y: 0, width: max(0, bounds.width - 16 - x), height: bounds.height)
    }
}
