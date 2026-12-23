import AppKit
import SummitKit
import SummitUI

// [aklib] The tag panel in AppKit (TagPanel's look and keys; TagPanelModel holds the state, so the SwiftUI panel and
// this one behave the same): header (title, selection count, ×), filter / create field, "Create tag … in <category>",
// the teaching empty state, every tag as a native checkbox row by category (one drawn view; AX checkbox children),
// "New category" footer. Re-drawn only when the tag store, the selection or the panel model changes.

@MainActor
final class TagPanelView: LKView {
    private let m = TagPanelModel.shared
    private weak var app: AppModel?
    private(set) var ids: [String] = []

    private let title = LKLabel()
    private let count = LKLabel()
    private let close = LKIconButton("xmark", size: 10, help: TagPanelS.close + "  (⌥⌘T)")
    private let headLine = LKHairline(NSTokens.lineSoft)
    private let field = LibFilterField(prompt: TagPanelS.filterPh)
    private let create = TagPanelCreateRow()
    private let createLine = LKHairline(NSTokens.lineSoft)
    private let empty = TagPanelEmpty()
    private let emptyLine = LKHairline(NSTokens.lineSoft)
    private let scroll = NSScrollView()
    let list = TagPanelList()
    private let footLine = LKHairline(NSTokens.lineSoft)
    private let newCat = TagPanelFooterButton(TagPanelS.newCategory)
    private let catField = LibFilterTextField()
    private let catCancel = LKIconButton("xmark", size: 9, help: L("cancel"))
    private var watch: ShellObservation?

    init(app: AppModel) {
        self.app = app
        super.init(frame: .zero)
        layer?.backgroundColor = NSTokens.bg.cgColor
        title.set(LKText.label(TagPanelS.title, 10, NSTokens.muted, tracking: 1.4))
        close.action = { TagPanelPrefs.state.open = false }
        close.uiAnchor("tagpanel.close")
        count.uiAnchor("tagpanel.count")
        field.uiAnchor("tagpanel.filter")
        field.onChange = { [weak self] s in self?.m.query = s; self?.m.cursor = nil }
        field.onCommand = { [weak self] sel in self?.fieldCommand(sel) ?? false }
        create.uiAnchor("tagpanel.create")
        create.category.uiAnchor("tagpanel.createCategory")
        create.onCreate = { [weak self] name in self?.activate(.create(name)) }
        create.category.action = { [weak self] in self?.pickCategory() }
        empty.uiAnchor("tagpanel.empty")
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.documentView = list
        scroll.uiAnchor("tagpanel.list")
        list.panel = self
        newCat.action = { [weak self] in self?.startCategory() }
        newCat.uiAnchor("tagpanel.newCategory")
        newCat.toolTip = TagPanelS.hint
        catField.isBordered = false; catField.drawsBackground = false; catField.focusRingType = .none
        catField.font = RailText.body(12); catField.textColor = NSTokens.text
        catField.placeholderAttributedString = NSAttributedString(string: TagPanelS.newCategoryPh, attributes: [.foregroundColor: NSTokens.faint, .font: RailText.body(12)])
        catField.target = self; catField.action = #selector(categorySubmitted)
        catCancel.action = { [weak self] in self?.endCategory() }
        [title, count, close, headLine, field, create, createLine, empty, emptyLine, scroll, footLine, newCat, catField, catCancel].forEach(addSubview)
        watch = ShellObservation(read: { [weak self] in self?.read() }, apply: { [weak self] in
            guard let self else { return }
            if self.isHidden { self.stale = true } else { self.refresh() }   // closed: caught up when it opens
        })
    }
    required init?(coder: NSCoder) { fatalError() }

    private var store: TagStore? { app?.tags }
    private var stale = true
    override var isHidden: Bool { didSet { if !isHidden, stale { refresh() } } }

    func set(ids new: [String]) {
        guard new != ids else { return }
        ids = new
        if isHidden { stale = true; return }
        m.cursor = nil
        refresh()
    }

    private func read() {
        _ = store?.revision
        _ = m.query; _ = m.cursor; _ = m.pending; _ = m.addingCategory; _ = m.createCategory
    }

    func refresh() {
        guard let s = store else { return }
        stale = false
        let n = Set(ids).count
        count.isHidden = ids.isEmpty
        if !ids.isEmpty { count.set(LKText.mono(TagPanelS.selected(n), 10.5, NSTokens.tube)) }
        field.set(text: m.query)
        let name = m.createName(s)
        create.isHidden = name == nil
        createLine.isHidden = false
        let sections = m.sections(s), items = m.items(s, sections)   // once: every tag's name is matched
        if let name {
            create.set(name: name, category: m.targetCategory(s), on: m.cursor.map { items.indices.contains($0) && items[$0] == .create(name) } ?? false)
        }
        empty.isHidden = !ids.isEmpty
        emptyLine.isHidden = !ids.isEmpty
        list.set(sections: sections, checks: s.checks(ids), counts: { s.count(of: $0) }, items: items, cursor: m.cursor,
                 enabled: !ids.isEmpty, noMatch: !m.query.isEmpty && sections.allSatisfy { $0.tags.isEmpty }, showEmptyCategory: m.query.isEmpty)
        newCat.isHidden = m.addingCategory
        catField.isHidden = !m.addingCategory
        catCancel.isHidden = !m.addingCategory
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let w = bounds.width, px = 1 / max(1, window?.backingScaleFactor ?? 2)
        var y: CGFloat = 0
        // Header: 34 pt, 12 pt left, 4 pt right.
        let cs = close.side
        close.frame = NSRect(x: w - 4 - cs.width, y: ((34 - cs.height) / 2).rounded(), width: cs.width, height: cs.height)
        let th = FastLabel.lineHeight(RailText.label(10))
        let tw = ceil(LKText.width(TagPanelS.title, 10, tracking: 1.4)) + 4
        title.frame = NSRect(x: 12, y: ((34 - th) / 2).rounded(), width: tw, height: th)
        if !count.isHidden {
            let ch = FastLabel.lineHeight(LKText.tabular(10.5))
            count.frame = NSRect(x: title.frame.maxX + 8, y: ((34 - ch) / 2).rounded(), width: max(0, close.frame.minX - 4 - title.frame.maxX - 8), height: ch)
        }
        y = 34
        headLine.frame = NSRect(x: 0, y: y, width: w, height: px); y += px
        field.frame = NSRect(x: 12, y: y + 8, width: max(0, w - 24), height: 28); y += 44
        if !create.isHidden { create.frame = NSRect(x: 0, y: y, width: w, height: 28); y += 28 }
        createLine.frame = NSRect(x: 0, y: y, width: w, height: px); y += px
        if !empty.isHidden {
            let eh = empty.height(for: w)
            empty.frame = NSRect(x: 0, y: y, width: w, height: eh); y += eh
            emptyLine.frame = NSRect(x: 0, y: y, width: w, height: px); y += px
        }
        let footH: CGFloat = 32
        let listH = max(0, bounds.height - y - px - footH)
        scroll.frame = NSRect(x: 0, y: y, width: w, height: listH)
        list.frame = NSRect(x: 0, y: 0, width: w, height: max(listH, list.contentHeight))
        y += listH
        footLine.frame = NSRect(x: 0, y: y, width: w, height: px); y += px
        newCat.frame = NSRect(x: 12, y: y + 5, width: min(w - 24, newCat.width), height: 22)
        let fh = FastLabel.lineHeight(RailText.body(12)) + 2
        catCancel.frame = NSRect(x: w - 12 - catCancel.side.width, y: y + ((footH - catCancel.side.height) / 2).rounded(), width: catCancel.side.width, height: catCancel.side.height)
        catField.frame = NSRect(x: 12, y: y + ((footH - fh) / 2).rounded(), width: max(0, catCancel.frame.minX - 8 - 12), height: fh)
    }
    override var isFlipped: Bool { true }

    // MARK: actions

    func activate(_ item: TagPanelModel.Item) {
        guard let s = store else { return }
        if case .tag = item { guard !ids.isEmpty else { return } }
        m.cursor = m.items(s).firstIndex(of: item)
        m.activate(item, ids: ids, store: s)
    }

    private func pickCategory() {
        guard let s = store else { return }
        let menu = NSMenu()
        for c in s.categories.map(\.name) + m.pending.filter({ s.category(named: $0) == nil }) {
            let i = NSMenuItem(title: c, action: #selector(categoryPicked(_:)), keyEquivalent: "")
            i.target = self
            menu.addItem(i)
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: create.category.bounds.height + 2), in: create.category)
    }
    @objc private func categoryPicked(_ i: NSMenuItem) { m.createCategory = i.title }

    private func startCategory() {
        m.addingCategory = true
        refresh()
        window?.makeFirstResponder(catField)
    }
    private func endCategory() { m.addingCategory = false; m.newCategory = ""; catField.stringValue = ""; refresh() }
    @objc private func categorySubmitted() {
        guard let s = store, m.addingCategory else { return }
        m.newCategory = catField.stringValue
        m.addCategory(s)
        catField.stringValue = ""
        refresh()
        window?.makeFirstResponder(field.field)
    }

    // MARK: keys

    /// The filter field's commands: ↓ into the list, ↩ submit, Esc (filter, then the table).
    private func fieldCommand(_ sel: Selector) -> Bool {
        switch sel {
        case #selector(NSResponder.moveDown(_:)): run(.down); return true
        case #selector(NSResponder.moveUp(_:)): run(.up); return true
        case #selector(NSResponder.insertNewline(_:)): run(.submit); return true
        case #selector(NSResponder.cancelOperation(_:)): run(.escape); return true
        default: return false
        }
    }

    @discardableResult
    func run(_ k: TagPanelModel.Key) -> Bool {
        guard let s = store else { return false }
        switch m.handle(k, ids: ids, store: s) {
        case .handled: return true
        case .ignored: return false
        case .focusList: window?.makeFirstResponder(list); list.scrollToCursor(); return true
        case .focusField: window?.makeFirstResponder(field.field); return true
        case .focusTable:
            window?.makeFirstResponder(nil)
            TagPanelModel.focusTable()
            return true
        }
    }

    /// Typing in the list goes to the filter.
    func typed(_ chars: String) {
        m.query += chars
        m.cursor = nil
        window?.makeFirstResponder(field.field)
        field.set(text: m.query)
        (field.field.currentEditor() as? NSTextView)?.moveToEndOfDocument(nil)
    }
}

/// Every tag as a row: native checkbox (drawn with NSButtonCell: on / mixed / off), colour dot, name, count; section
/// headers by category. One view draws them all; each row is an accessibility checkbox.
@MainActor
final class TagPanelList: LKView {
    weak var panel: TagPanelView?
    enum Line { case header(String), note(String), tag(TagInfo, TagCheck, Int, Int?) }   // tag, check, count, item index
    private var lines: [(Line, CGFloat, CGFloat)] = []   // line, y, height
    private var cursor: Int?
    private var enabled = false
    private var hoverRow: Int?
    private(set) var contentHeight: CGFloat = 0
    private let check: NSButtonCell = {
        let c = NSButtonCell()
        c.setButtonType(.switch)
        c.allowsMixedState = true
        c.title = ""
        c.controlSize = .small
        return c
    }()
    private var ax: [TagPanelRowAX]?   // made when asked for

    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self))
        setAccessibilityElement(true)
        setAccessibilityRole(.list)
        setAccessibilityLabel(TagPanelS.title)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func becomeFirstResponder() -> Bool { needsDisplay = true; return true }
    override func resignFirstResponder() -> Bool { needsDisplay = true; return true }
    private var focused: Bool { window?.firstResponder === self }

    func set(sections: [TagPanelModel.Section], checks: [Int: TagCheck], counts: (Int) -> Int, items: [TagPanelModel.Item],
             cursor: Int?, enabled: Bool, noMatch: Bool, showEmptyCategory: Bool) {
        let index = Dictionary(items.enumerated().map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
        var out: [(Line, CGFloat, CGFloat)] = []
        var y: CGFloat = 0
        if noMatch { out.append((.note(TagPanelS.noMatch), y, 28)); y += 28 }
        for sec in sections {
            out.append((.header(sec.name), y, 12 + 14 + 4)); y += 30
            if sec.tags.isEmpty && showEmptyCategory {
                let h = ceil(Self.noteHeight(TagPanelS.emptyCategory, width: max(40, bounds.width - 24))) + 4
                out.append((.note(TagPanelS.emptyCategory), y, h)); y += h
            }
            for t in sec.tags { out.append((.tag(t, checks[t.id] ?? .off, counts(t.id), index[.tag(t.id)]), y, 26)); y += 26 }
        }
        y += 8
        let old = lines, oldCursor = self.cursor, all = enabled != self.enabled || old.count != out.count
        lines = out
        self.cursor = cursor
        self.enabled = enabled
        ax = nil
        // [r32] Only what changed is drawn again: a song picked with the panel open redrew every tag (300: 15 ms).
        var changed: [NSRect] = []
        if !all {
            for i in out.indices where out[i].1 != old[i].1 || out[i].2 != old[i].2 || !Self.same(out[i].0, cursor, old[i].0, oldCursor) {
                changed.append(NSRect(x: 0, y: out[i].1, width: bounds.width, height: out[i].2))
            }
        }
        if all || changed.count > 40 { redrawAll() } else { changed.forEach { setNeedsDisplay($0) } }
        if contentHeight != y { contentHeight = y; superview?.superview?.needsLayout = true }
    }
    private static func same(_ a: Line, _ aCursor: Int?, _ b: Line, _ bCursor: Int?) -> Bool {
        switch (a, b) {
        case let (.header(x), .header(y)), let (.note(x), .note(y)): return x == y
        case let (.tag(t, c, n, i), .tag(t2, c2, n2, i2)):
            return t == t2 && c == c2 && n == n2 && (i != nil && i == aCursor) == (i2 != nil && i2 == bCursor)
        default: return false
        }
    }
    /// What is on screen now, the rest a slice per frame.
    private func redrawAll() {
        let vis = visibleRect
        guard RowStage.live, vis.height > 0, bounds.height > vis.height * 1.5 else { needsDisplay = true; return }
        setNeedsDisplay(vis)
        later = [NSRect(x: 0, y: vis.maxY, width: bounds.width, height: bounds.maxY - vis.maxY), NSRect(x: 0, y: 0, width: bounds.width, height: vis.minY)]
            .filter { $0.height > 0 }
        if !slicing { slicing = true; nextSlice() }
    }
    private var later: [NSRect] = []
    private var slicing = false
    private func nextSlice() {
        let t = Timer(timeInterval: 0.012, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                guard var r = self.later.first else { self.slicing = false; return }
                self.setNeedsDisplay(NSRect(x: 0, y: r.minY, width: r.width, height: min(400, r.height)))
                r.origin.y += 400; r.size.height -= 400
                if r.height > 0 { self.later[0] = r } else { self.later.removeFirst() }
                self.nextSlice()
            }
        }
        RunLoop.main.add(t, forMode: .common)
    }
    /// The checkbox, drawn once per state (an NSButtonCell draw per row was most of the list's drawing).
    private static var boxes: [Int: NSImage] = [:]
    private func box(_ c: TagCheck) -> NSImage {
        let key = (c == .on ? 1 : c == .mixed ? 2 : 0) + (enabled ? 10 : 0) + Int((window?.backingScaleFactor ?? 2) * 100)
        if let i = Self.boxes[key] { return i }
        let size = NSSize(width: 16, height: 16), scale = window?.backingScaleFactor ?? 2
        guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(16 * scale), pixelsHigh: Int(16 * scale), bitsPerSample: 8, samplesPerPixel: 4,
                                         hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
              let g = NSGraphicsContext(bitmapImageRep: rep) else { return NSImage(size: size) }
        rep.size = size
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = g
        check.state = c == .on ? .on : c == .mixed ? .mixed : .off
        check.isEnabled = enabled
        effectiveAppearance.performAsCurrentDrawingAppearance { check.draw(withFrame: NSRect(origin: .zero, size: size), in: self) }
        NSGraphicsContext.restoreGraphicsState()
        let img = NSImage(size: size)
        img.addRepresentation(rep)
        Self.boxes[key] = img
        return img
    }

    static func noteHeight(_ s: String, width: CGFloat) -> CGFloat {
        (s as NSString).boundingRect(with: NSSize(width: width, height: 1000), options: [.usesLineFragmentOrigin], attributes: [.font: RailText.body(11)]).height
    }

    override func draw(_ dirty: NSRect) {
        let w = bounds.width
        for (i, (line, y, h)) in lines.enumerated() where y + h >= dirty.minY && y <= dirty.maxY {
            let r = NSRect(x: 0, y: y, width: w, height: h)
            switch line {
            case .header(let name):
                let a = LKText.label(name, 9.5, NSTokens.faint, tracking: 1.4)
                a.draw(with: NSRect(x: 12, y: y + 12, width: w - 24, height: 14), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
            case .note(let s):
                NSAttributedString(string: s, attributes: [.font: RailText.body(11), .foregroundColor: NSTokens.faint])
                    .draw(with: NSRect(x: 12, y: y + 6, width: w - 24, height: h), options: [.usesLineFragmentOrigin])
            case .tag(let t, let c, let n, let item):
                let on = item != nil && item == cursor
                if on { (focused ? NSTokens.selection : NSTokens.hover).setFill(); r.fill() } else if hoverRow == i && enabled { NSTokens.hover.setFill(); r.fill() }
                let alpha: CGFloat = enabled ? 1 : 0.45
                box(c).draw(in: NSRect(x: 10, y: y + 5, width: 16, height: 16), from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
                TagsUI.color(t).withAlphaComponent(alpha).setFill()
                NSBezierPath(ovalIn: NSRect(x: 12 + 13 + 8, y: y + 10, width: 6, height: 6)).fill()
                let ns = NSAttributedString(string: String(n), attributes: [.font: LKText.tabular(10), .foregroundColor: NSTokens.faint.withAlphaComponent(NSTokens.faint.alphaComponent * alpha)])
                let nw = ceil(ns.size().width)
                ns.draw(at: NSPoint(x: w - 12 - nw, y: y + ((26 - ns.size().height) / 2).rounded()))
                let x0: CGFloat = 12 + 13 + 8 + 6 + 8
                let name = NSAttributedString(string: t.name, attributes: [.font: RailText.body(12.5), .foregroundColor: (c == .off ? NSTokens.text : NSTokens.hi).withAlphaComponent(alpha),
                                                                          .paragraphStyle: Self.truncate])
                let nh = name.size().height
                name.draw(with: NSRect(x: x0, y: y + ((26 - nh) / 2).rounded(), width: max(0, w - 12 - nw - 4 - x0), height: nh), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
            }
        }
    }
    static let truncate: NSParagraphStyle = { let p = NSMutableParagraphStyle(); p.lineBreakMode = .byTruncatingTail; return p }()

    private func row(at p: NSPoint) -> Int? {
        lines.firstIndex { _, y, h in p.y >= y && p.y < y + h }
    }
    override func mouseMoved(with e: NSEvent) {
        let r = row(at: convert(e.locationInWindow, from: nil))
        if r != hoverRow { hover(r) }
    }
    override func mouseExited(with e: NSEvent) { if hoverRow != nil { hover(nil) } }
    private func hover(_ r: Int?) {
        for i in [hoverRow, r].compactMap({ $0 }) where lines.indices.contains(i) { setNeedsDisplay(NSRect(x: 0, y: lines[i].1, width: bounds.width, height: lines[i].2)) }
        hoverRow = r
    }
    override func mouseDown(with e: NSEvent) {
        guard let i = row(at: convert(e.locationInWindow, from: nil)), case .tag(let t, _, _, _) = lines[i].0, enabled else { return }
        panel?.activate(.tag(t.id))
    }
    override func keyDown(with e: NSEvent) {
        guard let panel else { return super.keyDown(with: e) }
        switch e.keyCode {
        case 125: panel.run(.down); scrollToCursor()
        case 126: panel.run(.up); scrollToCursor()
        case 53: panel.run(.escape)
        case 36, 76, 49: panel.run(.toggle)
        default:
            if e.modifierFlags.intersection([.command, .control, .option]).isEmpty, let c = e.characters, let f = c.first, f.isLetter || f.isNumber {
                panel.typed(c)
            } else { super.keyDown(with: e) }
        }
    }
    func scrollToCursor() {
        guard let c = cursor ?? TagPanelModel.shared.cursor,
              let l = lines.first(where: { if case .tag(_, _, _, let i) = $0.0 { return i == c }; return false }) else { return }
        scrollToVisible(NSRect(x: 0, y: l.1, width: 1, height: l.2))
    }

    // MARK: accessibility

    private func rebuildAX() {
        ax = lines.compactMap { line, y, h in
            guard case .tag(let t, let c, _, _) = line else { return nil }
            let e = TagPanelRowAX(list: self, tag: t.id, rect: NSRect(x: 0, y: y, width: bounds.width, height: h))
            e.setAccessibilityLabel(t.name)
            e.setAccessibilityValue(c == .on ? 1 : c == .mixed ? 2 : 0)
            e.setAccessibilityEnabled(enabled)
            return e
        }
    }
    override func accessibilityChildren() -> [Any]? { if ax == nil { rebuildAX() }; return ax }
    func press(_ tag: Int) -> Bool { guard enabled else { return false }; panel?.activate(.tag(tag)); return true }
    func screenRect(_ r: NSRect) -> NSRect { window?.convertToScreen(convert(r, to: nil)) ?? .zero }
}

final class TagPanelRowAX: NSAccessibilityElement {
    weak var list: TagPanelList?
    let tag: Int
    let rect: NSRect
    @MainActor init(list: TagPanelList, tag: Int, rect: NSRect) {
        self.list = list; self.tag = tag; self.rect = rect
        super.init()
        setAccessibilityRole(.checkBox)
        setAccessibilityParent(list)
    }
    override func accessibilityFrame() -> NSRect { MainActor.assumeIsolated { list?.screenRect(rect) ?? .zero } }
    override func accessibilityPerformPress() -> Bool { MainActor.assumeIsolated { list?.press(tag) ?? false } }
}

/// "+ Create tag “x” in <category ▾>" (28 pt).
final class TagPanelCreateRow: LKView {
    let text = LKLabel()
    let category = LibLinkButton("", font: RailText.body(12, .medium))
    private let plus = NSImageView()
    var onCreate: (String) -> Void = { _ in }
    private var name = ""
    private var on = false
    override init(frame: NSRect) {
        super.init(frame: frame)
        plus.image = LKText.symbol("plus", 10, .semibold)
        plus.contentTintColor = NSTokens.sign
        text.lineBreakMode = .byTruncatingMiddle
        [plus, text, category].forEach(addSubview)
    }
    required init?(coder: NSCoder) { fatalError() }
    func set(name: String, category c: String, on: Bool) {
        self.name = name
        text.set(NSAttributedString(string: TagPanelS.create(name), attributes: [.font: RailText.body(12), .foregroundColor: NSTokens.text]))
        category.title = c
        category.needsDisplay = true
        if on != self.on { self.on = on; layer?.backgroundColor = on ? NSTokens.selection.cgColor : nil }
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let h = bounds.height
        let ps = plus.image?.size ?? NSSize(width: 10, height: 10)
        plus.frame = NSRect(x: 12, y: ((h - ps.height) / 2).rounded(), width: ps.width, height: ps.height)
        let cw = category.width
        let x = plus.frame.maxX + 6
        let tw = min(ceil(text.attributedStringValue.size().width) + 2, max(0, bounds.width - 12 - cw - 6 - x))
        let th = FastLabel.lineHeight(RailText.body(12))
        text.frame = NSRect(x: x, y: ((h - th) / 2).rounded(), width: tw, height: th)
        category.frame = NSRect(x: text.frame.maxX + 6, y: ((h - 22) / 2).rounded(), width: cw, height: 22)
    }
    override func mouseDown(with e: NSEvent) {
        if text.frame.contains(convert(e.locationInWindow, from: nil)) { onCreate(name) }
    }
}

/// The teaching empty state (no selection): icon, what to do, how.
final class TagPanelEmpty: LKView {
    private let icon = NSImageView()
    private let t = LKLabel()
    private let msg = NSTextField(wrappingLabelWithString: TagPanelS.selectHow)
    override init(frame: NSRect) {
        super.init(frame: frame)
        icon.image = LKText.symbol("cursorarrow.click", 18, .regular)
        icon.contentTintColor = NSTokens.faint
        t.set(NSAttributedString(string: TagPanelS.selectFirst, attributes: [.font: RailText.body(12.5, .medium), .foregroundColor: NSTokens.text]))
        t.alignment = .center
        msg.font = RailText.body(11); msg.textColor = NSTokens.muted; msg.alignment = .center
        msg.isSelectable = false; msg.drawsBackground = false
        [icon, t, msg].forEach(addSubview)
    }
    required init?(coder: NSCoder) { fatalError() }
    private var cache: (CGFloat, CGFloat)?
    private func msgHeight(_ w: CGFloat) -> CGFloat {
        if let c = cache, c.0 == w { return c.1 }
        let h = ceil(TagPanelList.noteHeight(TagPanelS.selectHow, width: max(20, w - 32 - 4)))
        cache = (w, h); return h
    }
    func height(for w: CGFloat) -> CGFloat { 16 + 22 + 6 + FastLabel.lineHeight(RailText.body(12.5, .medium)) + 6 + msgHeight(w) + 16 }
    override func layout() {
        super.layout()
        let w = bounds.width
        var y: CGFloat = 16
        let s = icon.image?.size ?? NSSize(width: 18, height: 18)
        icon.frame = NSRect(x: ((w - s.width) / 2).rounded(), y: y + ((22 - s.height) / 2).rounded(), width: s.width, height: s.height); y += 22 + 6
        let th = FastLabel.lineHeight(RailText.body(12.5, .medium))
        t.frame = NSRect(x: 16, y: y, width: max(0, w - 32), height: th); y += th + 6
        msg.frame = NSRect(x: 16, y: y, width: max(0, w - 32), height: msgHeight(w))
    }
}

/// "+ New category" (plain, muted).
final class TagPanelFooterButton: LKControl {
    init(_ title: String) {
        super.init(frame: .zero)
        self.title = title
    }
    required init?(coder: NSCoder) { fatalError() }
    private var text: NSAttributedString { NSAttributedString(string: title, attributes: [.font: RailText.body(11.5), .foregroundColor: hover ? NSTokens.text : NSTokens.muted]) }
    var width: CGFloat { 14 + 6 + ceil(text.size().width) + 2 }
    override func draw(_ dirtyRect: NSRect) {
        let img = tinted(LKText.symbol("plus", 10, .regular) ?? NSImage(), hover ? NSTokens.text : NSTokens.muted)
        img.draw(in: NSRect(x: 0, y: ((bounds.height - img.size.height) / 2).rounded(), width: img.size.width, height: img.size.height))
        let a = text
        a.draw(at: NSPoint(x: img.size.width + 6, y: ((bounds.height - a.size().height) / 2).rounded()))
    }
}
