import AppKit
import CoreText
import os

// [aklower] Fast table rows: a row view that draws all of its text columns itself, in one pass, from CTLines cached
// per text (`RowTextCache`). No NSTableCellView / NSTextField per cell: scrolling a new row on screen costs one
// layer and one draw (about 9 text fields, 9 layers and 9 draws per row before — the frames a fast flick dropped).
//
// How to adopt (any NSTableView list):
//   1. `tableView(_:viewFor:row:)` returns nil for the text columns (keep views only for controls: buttons, chips).
//   2. `tableView(_:rowViewForRow:)` returns a `FastRowView` (or a subclass drawing its own background / selection)
//      with `cells` set: one `FastRowView.Cell` per text column (its column identifier, text, font, colour).
//   3. When columns resize, move or hide: `FastRowView.invalidate(table)` (re-lays the rows' text, no reload).
//   4. Optional: `FastRowPrefetch.attach(table)` prepares the rows one screen ahead while the list is idle, and
//      `RowTextCache.shared.prefetch(_:)` typesets the text of the rows ahead off the main thread.

/// CTLines cached per (text, font, colour, width): typeset once per track, truncated once per column width.
/// [r35] What was used lately, in two halves: a full `new` becomes `old`, and the old `old` is freed on another thread.
/// One big dictionary emptied at its limit freed 30,000 lines inside a frame (8 ms), and grew by moving all
/// its entries at once.
struct TwoHalves<K: Hashable, V> {
    private struct Dead: @unchecked Sendable { var d: [K: V] }
    private var new: [K: V] = [:], old: [K: V] = [:]
    let half: Int
    init(half: Int) { self.half = half; new.reserveCapacity(half) }
    var count: Int { new.count + old.count }
    mutating func get(_ k: K) -> V? {
        if let v = new[k] { return v }
        guard let v = old[k] else { return nil }
        put(k, v)   // in use: it stays
        return v
    }
    mutating func put(_ k: K, _ v: V) {
        if new.count >= half {
            let dead = Dead(d: old)
            old = new
            new = Dictionary(minimumCapacity: half)
            DispatchQueue.global(qos: .utility).async { withExtendedLifetime(dead) {} }
        }
        new[k] = v
    }
    mutating func removeAll() { new = Dictionary(minimumCapacity: half); old = [:] }
}

public final class RowTextCache: @unchecked Sendable {
    public static let shared = RowTextCache()

    struct Key: Hashable {
        let text: String
        let font: NSFont
        let color: CGColor
        let width: Int   // in 1/2 pt; 0 = not truncated
    }

    private let lock = OSAllocatedUnfairLock()
    private var lines = TwoHalves<Key, CTLine>(half: 6_000)   // a full screen of rows is under 500

    public init() {}

    /// The line for `text`, cut with "…" to fit `width` (nil: as wide as it is).
    public func line(_ text: String, font: NSFont, color: CGColor, width: CGFloat?) -> CTLine {
        let w = width.map { max(1, Int(($0 * 2).rounded(.down))) } ?? 0
        let key = Key(text: text, font: font, color: color, width: w)
        if let l = lock.withLock({ lines.get(key) }) { return l }
        let l: CTLine
        if w == 0 {
            l = Self.make(text, font, color)
        } else {
            let full = line(text, font: font, color: color, width: nil)
            if CGFloat(CTLineGetTypographicBounds(full, nil, nil, nil)) <= CGFloat(w) / 2 + 0.01 {
                l = full
            } else {
                let token = Self.make("…", font, color)
                l = CTLineCreateTruncatedLine(full, Double(w) / 2, .end, token) ?? token
            }
        }
        lock.withLock {
            lines.put(key, l)
        }
        return l
    }

    /// Typesets these texts on a utility queue (rows about to come on screen).
    public func prefetch(_ items: [(text: String, font: NSFont, color: CGColor, width: CGFloat?)]) {
        guard !items.isEmpty else { return }
        nonisolated(unsafe) let items = items
        DispatchQueue.global(qos: .utility).async { [self] in
            for i in items { _ = line(i.text, font: i.font, color: i.color, width: i.width) }
        }
    }

    public func removeAll() { lock.withLock { lines.removeAll(); attributed.removeAll() } }

    struct AKey: Hashable { let text: NSAttributedString; let width: Int }
    private var attributed = TwoHalves<AKey, CTLine>(half: 2_500)
    /// A line from an AppKit attributed string (font, foreground colour, baseline offset), cut with "…" (in the last
    /// run's font and colour) to fit `width`.
    public func line(_ a: NSAttributedString, width: CGFloat?) -> CTLine {
        let w = width.map { max(1, Int(($0 * 2).rounded(.down))) } ?? 0
        let key = AKey(text: a, width: w)
        if let l = lock.withLock({ attributed.get(key) }) { return l }
        let full: CTLine
        if w == 0 {
            full = CTLineCreateWithAttributedString(Self.coreText(a))
        } else {
            full = line(a, width: nil)
        }
        var l = full
        if w > 0, CGFloat(CTLineGetTypographicBounds(full, nil, nil, nil)) > CGFloat(w) / 2 + 0.01, a.length > 0 {
            let last = a.attributes(at: a.length - 1, effectiveRange: nil)
            let token = CTLineCreateWithAttributedString(Self.coreText(NSAttributedString(string: "…", attributes: last)))
            l = CTLineCreateTruncatedLine(full, Double(w) / 2, .end, token) ?? token
        }
        lock.withLock {
            attributed.put(key, l)
        }
        return l
    }
    /// AppKit attributes → Core Text's (colours as CGColor, baseline offset).
    static func coreText(_ a: NSAttributedString) -> NSAttributedString {
        let m = NSMutableAttributedString(string: a.string)
        a.enumerateAttributes(in: NSRange(location: 0, length: a.length)) { attrs, r, _ in
            var out: [NSAttributedString.Key: Any] = [:]
            if let f = attrs[.font] { out[NSAttributedString.Key(kCTFontAttributeName as String)] = f }
            if let c = attrs[.foregroundColor] as? NSColor { out[NSAttributedString.Key(kCTForegroundColorAttributeName as String)] = c.cgColor }
            if let b = attrs[.baselineOffset] as? NSNumber { out[NSAttributedString.Key(kCTBaselineOffsetAttributeName as String)] = b }
            m.setAttributes(out, range: r)
        }
        return m
    }

    private static func make(_ s: String, _ font: NSFont, _ color: CGColor) -> CTLine {
        let a = NSAttributedString(string: s, attributes: [
            NSAttributedString.Key(kCTFontAttributeName as String): font,
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): color,
        ])
        return CTLineCreateWithAttributedString(a)
    }
}

/// A table row that draws its text columns itself (see the top of this file).
open class FastRowView: NSTableRowView {
    public struct Cell: Equatable {
        public var column: NSUserInterfaceItemIdentifier
        public var text: String
        public var font: NSFont
        public var color: NSColor
        public var right: Bool
        /// A small coloured chip with a letter before the text (deck letters).
        public var badge: Badge?
        /// Marks after the text (SF Symbols: stems, pairs, lights).
        public var trailing: [NSImage]
        public var tip: String?
        /// Cell padding (each side) and the text's own inset inside it (NSTextField's 2 pt).
        public var pad: CGFloat
        public var textInset: CGFloat
        /// Rich text instead of `text` / `font` / `color` (tag chips: coloured dots and names).
        public var attributed: NSAttributedString?
        /// A line box of this height centred in the row (FastLabel's), instead of the row's `lineBox` (NSTextField's).
        public var centredBox: CGFloat?

        public struct Badge: Equatable {
            public var text: String
            public var fill: NSColor
            public var ink: NSColor
            public init(text: String, fill: NSColor, ink: NSColor) { self.text = text; self.fill = fill; self.ink = ink }
        }

        public init(column: NSUserInterfaceItemIdentifier, text: String, font: NSFont, color: NSColor, right: Bool = false,
                    badge: Badge? = nil, trailing: [NSImage] = [], tip: String? = nil, pad: CGFloat = 8, textInset: CGFloat = 2,
                    attributed: NSAttributedString? = nil, centredBox: CGFloat? = nil) {
            self.column = column; self.text = text; self.font = font; self.color = color; self.right = right
            self.badge = badge; self.trailing = trailing; self.tip = tip; self.pad = pad; self.textInset = textInset
            self.attributed = attributed; self.centredBox = centredBox
        }
    }

    public var cells: [Cell] = [] { didSet { if cells != oldValue { needsDisplay = true; drawn = [:]; axTexts = nil } } }

    // Accessibility: each drawn text is a static text element (VoiceOver reads the row; UI lint sees the text).
    private var axTexts: [NSAccessibilityElement]?
    open override func accessibilityChildren() -> [Any]? {
        let views = super.accessibilityChildren() ?? []
        if axTexts == nil {
            axTexts = cells.enumerated().map { i, c in
                let e = FastRowTextElement()
                e.row = self; e.index = i
                e.setAccessibilityRole(.staticText)
                e.setAccessibilityValue(c.text)
                e.setAccessibilityParent(self)
                return e
            }
        }
        return views + (axTexts ?? []).filter { drawn[($0 as! FastRowTextElement).index] != nil }
    }
    fileprivate func drawnRect(_ i: Int) -> NSRect { drawn[i] ?? .zero }
    /// The tooltip where no cell has one.
    public var rowTip: String?
    /// Text line box (NSTextField label height) the text sits in, centred in the row.
    public var lineBox: CGFloat = 16
    public static let badgeFont = NSFont.systemFont(ofSize: 9.5, weight: .heavy)

    public override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        layerContentsPlacement = .topLeft   // a row waiting for its turn (`RowStage`) isn't stretched to its new width
        // The row's control cells (buttons, chips) draw into the row's own layer: one layer per row (each layer a
        // scroll brings on screen is committed and uploaded to the render server; a row was 4).
        canDrawSubviewsIntoLayer = true
    }
    public required init?(coder: NSCoder) { fatalError() }

    /// Re-lays every row's text after columns resized / moved / hid (no reload).
    @MainActor public static func invalidate(_ table: NSTableView) {
        table.enumerateAvailableRowViews { v, _ in if v is FastRowView { v.needsDisplay = true } }
    }

    open override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)   // background, selection, separator
        guard !cells.isEmpty, let table = superview as? NSTableView, let ctx = NSGraphicsContext.current?.cgContext else { return }
        let appearance = effectiveAppearance
        appearance.performAsCurrentDrawingAppearance {
            drawCells(table, ctx, dirtyRect)
        }
    }

    /// Where each cell's text was last drawn (row coordinates): its accessibility element's frame.
    private var drawn: [Int: NSRect] = [:]
    private func drawCells(_ table: NSTableView, _ ctx: CGContext, _ dirty: NSRect) {
        let h = bounds.height
        let flipped = isFlipped
        for (ci, c) in cells.enumerated() {
            let col = table.column(withIdentifier: c.column)
            guard col >= 0, !table.tableColumns[col].isHidden else { continue }
            let cr = table.rect(ofColumn: col)
            let colRect = NSRect(x: cr.minX, y: 0, width: cr.width, height: h)
            guard colRect.intersects(dirty) else { continue }
            var x = colRect.minX + c.pad
            var right = colRect.maxX - c.pad
            if let b = c.badge {
                let br = NSRect(x: x, y: ((h - 14) / 2).rounded(.down), width: 15, height: 14)
                ctx.saveGState()
                ctx.setFillColor(b.fill.cgColor)
                ctx.addPath(CGPath(roundedRect: br, cornerWidth: 2, cornerHeight: 2, transform: nil))
                ctx.fillPath()
                ctx.restoreGState()
                let bl = RowTextCache.shared.line(b.text, font: Self.badgeFont, color: b.ink.cgColor, width: nil)
                let bw = CGFloat(CTLineGetTypographicBounds(bl, nil, nil, nil))
                drawLine(bl, ctx, x: ((br.minX + (br.width - bw) / 2) * 2).rounded() / 2, top: br.minY, box: br.height, font: Self.badgeFont, flipped: flipped)
                x += 20
            }
            x += c.textInset
            right -= c.textInset
            guard right > x else { continue }
            // Marks after the text: room kept for them (the text is cut first).
            let gap: CTLine? = c.trailing.isEmpty ? nil : RowTextCache.shared.line("  ", font: c.font, color: c.color.cgColor, width: nil)
            let gapW = gap.map { CGFloat(CTLineGetTypographicBounds($0, nil, nil, nil)) } ?? 0
            let marksW = c.trailing.reduce(0) { $0 + gapW + $1.size.width }
            let avail = right - x - marksW
            guard avail > 4 else { continue }
            let line = c.attributed.map { RowTextCache.shared.line($0, width: avail) }
                ?? RowTextCache.shared.line(c.text, font: c.font, color: c.color.cgColor, width: avail)
            let lw = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
            let tx = c.right ? right - lw : x
            let box = c.centredBox ?? lineBox
            let top = c.centredBox != nil ? (h - box) / 2 : ((h - lineBox) / 2).rounded(.down)
            drawLine(line, ctx, x: tx, top: top, box: box, font: c.font, flipped: flipped)
            drawn[ci] = NSRect(x: x, y: flipped ? top : h - top - box, width: right - x, height: box)   // the text field's frame, as before
            var mx = tx + lw
            for img in c.trailing {
                mx += gapW
                // As an NSTextAttachment with bounds.y -1.5: 1.5 pt below the baseline.
                let base = top + c.font.ascender.rounded()
                let r = NSRect(x: mx, y: flipped ? base + 1.5 - img.size.height : h - base - 1.5, width: img.size.width, height: img.size.height)
                img.draw(in: r, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
                mx += img.size.width
            }
        }
    }

    /// Draws `line` with its baseline where NSTextField puts it (top of the line box + ascender).
    private func drawLine(_ line: CTLine, _ ctx: CGContext, x: CGFloat, top: CGFloat, box: CGFloat, font: NSFont, flipped: Bool) {
        let base = top + font.ascender.rounded()
        ctx.saveGState()
        ctx.textMatrix = .identity
        if flipped {
            ctx.translateBy(x: x, y: base)
            ctx.scaleBy(x: 1, y: -1)
        } else {
            ctx.translateBy(x: x, y: bounds.height - base)
        }
        ctx.textPosition = .zero
        CTLineDraw(line, ctx)
        ctx.restoreGState()
    }

    // Tooltips: the cell under the pointer, else the row's.
    open override func layout() {
        super.layout()
        plainColour()
        if lastTipSize != bounds.size {
            lastTipSize = bounds.size
            RowTips.queue(self)
        }
    }
    /// Registers the row's tooltip areas (`RowTips` calls it when things are quiet).
    func refreshTips() {
        removeAllToolTips()
        addToolTip(bounds, owner: self, userData: nil)
    }

    // [r32] Staged redraws (`RowStage`).
    var stage: RowStage? { nil }
    open override var needsDisplay: Bool {
        get { super.needsDisplay }
        set { if newValue, stage?.hold(self) == true { return }; super.needsDisplay = newValue }
    }
    open override func setNeedsDisplay(_ r: NSRect) {
        if stage?.hold(self) == true { return }
        super.setNeedsDisplay(r)
    }
    func displayNow() { super.needsDisplay = true }
    private var lastTipSize: CGSize = .zero
}

extension FastRowView: NSViewToolTipOwner {
    public func view(_ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint, userData data: UnsafeMutableRawPointer?) -> String {
        if let table = superview as? NSTableView {
            for c in cells {
                let col = table.column(withIdentifier: c.column)
                guard col >= 0 else { continue }
                let r = table.rect(ofColumn: col)
                if point.x >= r.minX, point.x < r.maxX, let t = c.tip { return t }
            }
        }
        return rowTip ?? ""
    }
}

/// Prepares the rows one screen above and below the visible ones while the list is idle (row views made and drawn
/// ahead of a scroll: AppKit's prepared-content rect).
@MainActor public enum FastRowPrefetch {
    /// `cells`: the row's cells (their text is typeset off the main thread one screen ahead as the list scrolls).
    public static func attach(_ table: NSTableView, cells: ((Int) -> [FastRowView.Cell])? = nil) {
        guard let clip = table.enclosingScrollView?.contentView else { return }
        clip.postsBoundsChangedNotifications = true
        let box = Box(table)
        box.cells = cells
        // [sw-bugs] The table owns the box and the observer: a strong box here kept both for good.
        NoteObservers.of(table).on(NSView.boundsDidChangeNotification, object: clip) { [weak box] _ in
            MainActor.assumeIsolated { box?.scrolled(); box?.schedule() }
        }
        box.schedule()
        objc_setAssociatedObject(table, &key, box, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    nonisolated(unsafe) private static var key = 0

    @MainActor final class Box {
        weak var table: NSTableView?
        var timer: Timer?
        var cells: ((Int) -> [FastRowView.Cell])?
        var lastY: CGFloat = 0
        var typesetTo = -1, typesetFrom = Int.max, typesetRows = -1
        init(_ t: NSTableView) { table = t }
        /// Typesets the text of the next screenful in the scroll direction off the main thread (once per row).
        func scrolled() {
            guard let table, let cells else { return }
            if table.numberOfRows != typesetRows { typesetRows = table.numberOfRows; typesetTo = -1; typesetFrom = Int.max }
            let v = table.visibleRect
            let down = v.minY >= lastY
            lastY = v.minY
            let vis = table.rows(in: v)
            guard vis.length > 0 else { return }
            let range: Range<Int>
            if down {
                let from = max(vis.location + vis.length, typesetTo + 1)
                let to = min(table.numberOfRows, vis.location + 2 * vis.length)
                guard from < to else { return }
                range = from..<to; typesetTo = to - 1
            } else {
                let to = min(vis.location, typesetFrom)
                let from = max(0, vis.location - vis.length)
                guard from < to else { return }
                range = from..<to; typesetFrom = from
            }
            var items: [(text: String, font: NSFont, color: CGColor, width: CGFloat?)] = []
            for r in range { for c in cells(r) { items.append((c.text, c.font, c.color.cgColor, nil)) } }
            RowTextCache.shared.prefetch(items)
        }
        /// After the scroll settles (80 ms without movement): prepare one screen each way.
        func schedule() {
            timer?.invalidate()
            let t = Timer(timeInterval: 0.08, repeats: false) { [weak self] _ in MainActor.assumeIsolated { self?.prepare() } }
            RunLoop.main.add(t, forMode: .common)
            timer = t
        }
        func prepare() {
            guard let table, table.window != nil else { return }
            let v = table.visibleRect
            guard v.height > 0 else { return }
            let want = v.insetBy(dx: 0, dy: -v.height).intersection(table.bounds)
            if !table.preparedContentRect.contains(want) { table.prepareContent(in: want) }
        }
    }
}

final class FastRowTextElement: NSAccessibilityElement {
    weak var row: FastRowView?
    var index = 0
    override func accessibilityFrameInParentSpace() -> NSRect {
        MainActor.assumeIsolated {
            guard let row else { return .zero }
            let r = row.drawnRect(index)
            // Parent space is unflipped (origin bottom-left).
            return row.isFlipped ? NSRect(x: r.minX, y: row.bounds.height - r.maxY, width: r.width, height: r.height) : r
        }
    }
}

extension NSScrollView {
    /// [r35] AppKit drew a list's clip view, a plain area behind its rows, again on every scroll step. Its colour (if it
    /// has one) is the layer's instead, and nothing is drawn. (Lighting's shows list only: the track tables were no quicker.)
    public func quietClip() {
        let clip = contentView, colour = drawsBackground ? backgroundColor : nil
        drawsBackground = false
        clip.drawsBackground = false
        clip.wantsLayer = true
        clip.layerContentsRedrawPolicy = .never
        clip.layer?.backgroundColor = colour?.cgColor
    }
}

extension NSView {
    /// [r32] 8 bits a channel for what this view draws. AppKit draws into a sublayer of the view's layer, and on an XDR
    /// display gave it a half-float bitmap (1 MB a table row, slower to fill and to blend text into). For views that
    /// draw flat sRGB colours and text; a view with gradients keeps the deep one.
    func plainColour() {
        guard let subs = layer?.sublayers else { return }
        for l in subs where l.delegate == nil || l.delegate === self {
            if l.contentsFormat != .RGBA8Uint { l.contentsFormat = .RGBA8Uint }
        }
    }
}
