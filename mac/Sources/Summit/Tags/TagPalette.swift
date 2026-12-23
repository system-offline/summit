import AppKit
import SummitKit
import SummitUI

// [tagui] ⌘T: a small palette over the window. Type to filter, ↑↓ to move, ↩ toggles the tag across the selection
// (adds it to all unless all have it, then removes it), Esc or a click outside closes. Shows which tags the
// selection has fully (✓) or partly (–, "n of m"). A name no tag has offers "Create “name” in <category>".

@MainActor @Observable
final class TagPaletteModel {
    var ids: [String] = []
    var query = ""
    var cursor = 0
    /// Bumped after every toggle (the rows re-read the store).
    var tick = 0

    enum Row: Hashable {
        case tag(Int)
        case create(String, category: Int)
    }

    func rows(_ s: TagStore) -> [Row] {
        _ = tick
        let q = query.trimmingCharacters(in: .whitespaces)
        let words = BrowseModel.words(q)
        let cov = s.coverage(ids)
        var tags = s.tags.filter { t in
            guard !words.isEmpty else { return true }
            let hay = BrowseModel.words(t.name + " " + (s.category(t.category)?.name ?? "")).joined(separator: " ")
            return words.allSatisfy { hay.contains($0) }
        }
        // The selection's tags first, then recent, then the catalogue order.
        let recent = Dictionary(s.recent.enumerated().map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
        let catPos = Dictionary(s.categories.map { ($0.id, $0.position) }, uniquingKeysWith: { a, _ in a })
        tags.sort { a, b in
            let ha = (cov[a.id] ?? 0) > 0 ? 0 : 1, hb = (cov[b.id] ?? 0) > 0 ? 0 : 1
            if ha != hb { return ha < hb }
            let ra = recent[a.id] ?? 99, rb = recent[b.id] ?? 99
            if ra != rb { return ra < rb }
            return (catPos[a.category] ?? 99, a.position, a.id) < (catPos[b.category] ?? 99, b.position, b.id)
        }
        var out = tags.map { Row.tag($0.id) }
        if !q.isEmpty, !s.tags.contains(where: { $0.name.caseInsensitiveCompare(q) == .orderedSame }) {
            out += s.categories.map { Row.create(q, category: $0.id) }
        }
        return out
    }
}

@MainActor
final class TagPalette: NSObject, NSWindowDelegate {
    static let shared = TagPalette()
    let model = TagPaletteModel()
    private(set) var panel: NSPanel?
    private var monitor: Any?
    var isOpen: Bool { panel?.isVisible == true }

    /// The window and its view, made once (at idle, or by the first ⌘T) and kept: only filled when it opens.
    private var kept: (PalettePanel, TagPaletteView)?
    /// Made ahead, not put together yet (each a step of its own: together 5 ms).
    private var warmWindow: PalettePanel?, warmView: TagPaletteView?
    private func made(_ app: AppModel) -> (PalettePanel, TagPaletteView) {
        if let kept, kept.1.app === app { return kept }
        let p = warmWindow ?? ShellPanelHost.window(size: TagPaletteView.size)
        let v = warmView.flatMap { $0.app === app ? $0 : nil } ?? TagPaletteView(m: model, app: app)
        warmWindow = nil; warmView = nil
        p.contentView = v
        kept = (p, v)
        return (p, v)
    }
    func warm(_ app: AppModel) {
        Prewarm.idle("tag popup window") { [weak self] in
            if let self, self.kept == nil { self.warmWindow = ShellPanelHost.window(size: TagPaletteView.size) }
            return false
        }
        Prewarm.idle("tag popup parts") {   // the view's cold first uses
            _ = LKText.symbol("tag", 13, .regular); _ = (Typo.nsBody(14), Typo.nsBody(10.5))
            _ = NSScrollView(); _ = TagPaletteList()
            return false
        }
        Prewarm.idle("tag popup view") { [weak self, weak app] in
            if let self, let app, self.kept == nil { self.warmView = TagPaletteView(m: self.model, app: app) }
            return false
        }
        Prewarm.idle("tag popup") { [weak self, weak app] in
            guard let self, let app, !self.isOpen else { return false }
            let p = self.made(app).0
            Prewarm.idle("tag popup layout") { [weak self] in
                guard let self, !self.isOpen else { return false }
                p.contentView?.layoutSubtreeIfNeeded()
                Prewarm.idle("tag popup draw") { p.displayIfNeeded(); return false }
                return false
            }
            return false
        }
    }

    func open(ids: [String], create: Bool = false, in window: NSWindow? = nil) {
        close()
        guard let app = TagsUI.shared.model else { return }
        model.ids = ids
        model.query = ""
        model.cursor = 0
        let (p, v) = made(app)
        v.create = create
        p.delegate = self
        p.onCancel = { [weak self] in self?.close() }
        v.refresh()
        let w = window ?? NSApp.keyWindow ?? app.window
        p.alphaValue = w?.alphaValue ?? 1   // (UI tests host windows invisibly: so is the palette)
        if let f = w?.frame {
            p.setFrameOrigin(NSPoint(x: f.midX - 230, y: f.maxY - 140 - 420))
        } else {
            p.center()
        }
        panel = p
        p.makeKeyAndOrderFront(nil)
        v.opened()
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] e in
            guard let self, self.isOpen, e.window === self.panel else { return e }
            return self.handle(e.keyCode) ? nil : e
        }
    }

    /// ↑ ↓ ↩ Esc (true = handled). Tests call it directly.
    @discardableResult
    func handle(_ keyCode: UInt16) -> Bool {
        guard let s = TagsUI.shared.store else { return false }
        let rows = model.rows(s)
        switch keyCode {
        case 125: model.cursor = min(model.cursor + 1, max(rows.count - 1, 0)); return true
        case 126: model.cursor = max(model.cursor - 1, 0); return true
        case 36, 76:
            if rows.indices.contains(model.cursor) { activate(rows[model.cursor]) }
            return true
        case 53: close(); return true
        default: return false
        }
    }

    func activate(_ row: TagPaletteModel.Row) {
        guard let s = TagsUI.shared.store else { return }
        switch row {
        case .tag(let id):
            let n = s.coverage(model.ids)[id] ?? 0
            if n == model.ids.count { TagsUI.shared.remove(id, from: model.ids) } else { TagsUI.shared.add(id, to: model.ids) }
            model.tick += 1
        case let .create(name, cat):
            let ids = model.ids
            Task {
                if let id = await s.create(name: name, category: cat) {
                    TagsUI.shared.add(id, to: ids)
                    model.query = ""
                    model.cursor = 0
                    model.tick += 1
                }
            }
        }
    }

    func close() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        let p = panel
        panel = nil
        p?.orderOut(nil)
    }

    func windowDidResignKey(_ notification: Notification) {
        // A click outside closes it (but not while it's being opened in a test without a key window).
        if (notification.object as? NSWindow) === panel, NSApp.isActive { close() }
    }
}

final class PalettePanel: NSPanel {
    var onCancel: (() -> Void)?
    override var canBecomeKey: Bool { true }
    override func cancelOperation(_ sender: Any?) { onCancel?() }
}

/// The popup's content: a text field, the tags (one view draws the rows), a hint.
@MainActor final class TagPaletteView: LKView, NSTextFieldDelegate {
    static let size = CGSize(width: 460, height: 420), rowH: CGFloat = 28
    private let m: TagPaletteModel
    private(set) weak var app: AppModel?
    var create = false
    let field = NSTextField()
    private let icon = NSImageView()
    private let count = LKLabel()
    private let line1 = LKHairline(), line2 = LKHairline()
    private let hint = NSTextField(labelWithString: L("tag.pal.hint", en: "↩ add to all (or remove when all have it) · ↑↓ move · Esc close"))
    private let scroll = NSScrollView()
    private let list = TagPaletteList()
    private var watch: ShellObservation?
    private var shown: [TagPaletteModel.Row] = []
    private var cursor = -1

    init(m: TagPaletteModel, app: AppModel) {
        self.m = m; self.app = app
        super.init(frame: NSRect(origin: .zero, size: Self.size))
        layer?.backgroundColor = NSColor(srgbRed: 6 / 255, green: 12 / 255, blue: 30 / 255, alpha: 1).cgColor
        layer?.borderColor = NSTokens.line.cgColor
        layer?.borderWidth = 1
        layer?.cornerRadius = Tokens.radiusLarge
        layer?.masksToBounds = true
        uiAnchor("tag.palette")
        icon.image = LKText.symbol("tag", 13, .regular)
        icon.contentTintColor = NSTokens.sign
        icon.setAccessibilityElement(false)
        field.isBordered = false; field.drawsBackground = false; field.focusRingType = .none
        field.font = Typo.nsBody(14); field.textColor = NSTokens.text
        field.cell?.isScrollable = true; field.cell?.wraps = false
        field.delegate = self
        hint.font = Typo.nsBody(10.5); hint.textColor = NSTokens.faint; hint.lineBreakMode = .byTruncatingTail
        scroll.drawsBackground = false; scroll.hasVerticalScroller = true; scroll.scrollerStyle = .overlay; scroll.autohidesScrollers = true
        scroll.documentView = list
        list.pick = { [weak self] i in
            guard let self, self.shown.indices.contains(i) else { return }
            self.m.cursor = i
            TagPalette.shared.activate(self.shown[i])
        }
        [icon, field, count, line1, scroll, line2, hint].forEach(addSubview)
        watch = ShellObservation(read: { [weak self] in
            guard let self else { return }
            _ = self.m.ids; _ = self.m.query; _ = self.m.cursor; _ = self.m.tick
            _ = self.app?.tags.revision
        }, apply: { [weak self] in if TagPalette.shared.isOpen { self?.refresh() } })
    }
    required init?(coder: NSCoder) { fatalError() }

    func opened() { window?.makeFirstResponder(field) }

    func refresh() {
        guard let s = app?.tags else { return }
        if field.stringValue != m.query { field.stringValue = m.query }
        let prompt = create ? L("tag.pal.newPh", en: "Name the new tag…") : L("tag.pal.ph", en: "Tag {n} tracks…", ["n": m.ids.count])
        if field.placeholderAttributedString?.string != prompt {
            field.placeholderAttributedString = NSAttributedString(string: prompt, attributes: [.foregroundColor: NSColor.placeholderTextColor, .font: Typo.nsBody(14)])
            field.setAccessibilityLabel(prompt)
        }
        count.set(LKText.mono(L("tag.pal.count", en: "{n} selected", ["n": m.ids.count]), 10.5, NSTokens.faint))
        let rows = m.rows(s), cov = s.coverage(m.ids), n = m.ids.count
        list.set(rows.enumerated().map { i, r in
            switch r {
            case .tag(let id):
                let t = s.tag(id), k = cov[id] ?? 0
                return .init(mark: n > 0 && k == n ? "✓" : k > 0 ? "–" : "", dot: t.map(TagsUI.color) ?? .gray, title: t?.name ?? "",
                             group: s.category(t?.category ?? 0)?.name ?? "", part: k > 0 && k < n ? TagS.nOfM(k, n) : "", total: s.count(of: id).formatted(), on: i == m.cursor)
            case let .create(name, cat):
                return .init(mark: "+", dot: nil, title: L("tag.pal.create", en: "Create “{t}” in {c}", ["t": name, "c": s.category(cat)?.name ?? ""]),
                             group: "", part: "", total: "", on: i == m.cursor)
            }
        })
        let moved = cursor != m.cursor
        cursor = m.cursor
        if rows != shown { shown = rows; needsLayout = true; place() }
        if moved, shown.indices.contains(cursor) { list.scrollToVisible(list.rowRect(cursor)) }
    }
    private func place() {
        list.frame = NSRect(x: 0, y: 0, width: Self.size.width, height: max(scroll.contentView.bounds.height, CGFloat(shown.count) * Self.rowH))
    }
    override func layout() {
        super.layout()
        let w = Self.size.width, h = Self.size.height
        icon.frame = NSRect(x: Tokens.s3, y: 13, width: 18, height: 18)
        let cw = ceil(count.attributedStringValue.size().width) + 6, ch = FastLabel.lineHeight(LKText.tabular(10.5))
        count.frame = NSRect(x: w - Tokens.s3 - cw, y: ((44 - ch) / 2).rounded(), width: cw, height: ch)
        let fh = ceil(field.intrinsicContentSize.height), fx = Tokens.s3 + 18 + Tokens.s2 - 2
        field.frame = NSRect(x: fx, y: ((44 - fh) / 2).rounded(), width: w - Tokens.s3 - cw - Tokens.s2 - fx, height: fh)
        line1.frame = NSRect(x: 0, y: 44, width: w, height: line1.thickness)
        scroll.frame = NSRect(x: 0, y: 45, width: w, height: h - 45 - 27)
        place()
        line2.frame = NSRect(x: 0, y: h - 27, width: w, height: line2.thickness)
        let hh = ceil(hint.intrinsicContentSize.height)
        hint.frame = NSRect(x: Tokens.s3 - 2, y: h - 26 + ((26 - hh) / 2).rounded(), width: w - Tokens.s3 * 2, height: hh)
    }
    func controlTextDidChange(_ n: Notification) { m.query = field.stringValue; m.cursor = 0 }
}

/// The popup's rows: mark, color dot, tag, category, how many of the selection, how many tracks in all.
@MainActor final class TagPaletteList: LKView {
    struct Item: Equatable { var mark: String, dot: NSColor?, title: String, group: String, part: String, total: String, on: Bool }
    var pick: (Int) -> Void = { _ in }
    private var items: [Item] = []

    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        setAccessibilityElement(true)
        setAccessibilityRole(.list)
        setAccessibilityLabel(TagPanelS.title)
    }
    required init?(coder: NSCoder) { fatalError() }

    func rowRect(_ i: Int) -> NSRect { NSRect(x: 0, y: CGFloat(i) * TagPaletteView.rowH, width: TagPaletteView.size.width, height: TagPaletteView.rowH) }
    func set(_ new: [Item]) {
        guard new != items else { return }
        if new.count == items.count { for i in new.indices where new[i] != items[i] { setNeedsDisplay(rowRect(i)) } } else { needsDisplay = true }
        items = new
    }
    override func draw(_ dirty: NSRect) {
        let h = TagPaletteView.rowH
        let a = max(0, Int(dirty.minY / h)), b = min(items.count, Int((dirty.maxY / h).rounded(.up)))
        guard a < b else { return }
        for i in a..<b {
            let it = items[i], top = CGFloat(i) * h
            if it.on { NSTokens.selection.setFill(); rowRect(i).fill() }
            func y(_ s: NSAttributedString) -> CGFloat { top + ((h - s.size().height) / 2).rounded() }
            var x = Tokens.s3, right = bounds.width - Tokens.s3
            if !it.mark.isEmpty {
                let s = LKText.mono(it.mark, 12, it.dot == nil ? NSTokens.sign : NSColor(srgbRed: 0x6F / 255, green: 1, blue: 0xE0 / 255, alpha: 1))
                s.draw(at: NSPoint(x: x + ((14 - s.size().width) / 2).rounded(), y: y(s)))
            }
            x += 14 + Tokens.s2
            if let d = it.dot {
                d.setFill()
                NSBezierPath(ovalIn: NSRect(x: x, y: top + (h - 7) / 2, width: 7, height: 7)).fill()
                x += 7 + Tokens.s2
            }
            if !it.total.isEmpty {
                let s = LKText.mono(it.total, 10.5, NSTokens.faint), w = ceil(s.size().width)
                s.draw(at: NSPoint(x: right - w, y: y(s)))
                right -= max(34, w) + Tokens.s2
            }
            if !it.part.isEmpty {
                let s = LKText.mono(it.part, 10.5, NSTokens.muted), w = ceil(s.size().width)
                s.draw(at: NSPoint(x: right - w, y: y(s)))
                right -= w + Tokens.s2
            }
            let cut: NSString.DrawingOptions = [.usesLineFragmentOrigin, .truncatesLastVisibleLine]
            let t = LKText.body(it.title, 13, NSTokens.text), tw = min(ceil(t.size().width), max(0, right - x))
            t.draw(with: NSRect(x: x, y: y(t), width: tw, height: h), options: cut)
            x += tw + Tokens.s2
            if !it.group.isEmpty, right - x > 20 {
                let g = LKText.body(it.group, 11, NSTokens.faint)
                g.draw(with: NSRect(x: x, y: y(g), width: right - x, height: h), options: cut)
            }
        }
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        if bounds.contains(p) { pick(Int(p.y / TagPaletteView.rowH)) }
    }
    override func accessibilityChildren() -> [Any]? {
        items.enumerated().map { i, it in
            let el = PaletteRowAX { [weak self] in self?.pick(i) }
            el.setAccessibilityRole(it.dot == nil ? .button : .checkBox)
            el.setAccessibilityLabel([it.title, it.group, it.part].filter { !$0.isEmpty }.joined(separator: ", "))
            if it.dot != nil { el.setAccessibilityValue(it.mark == "✓" ? 1 : it.mark.isEmpty ? 0 : 2) }
            el.setAccessibilityParent(self)
            el.setAccessibilityFrameInParentSpace(NSRect(x: 0, y: bounds.height - CGFloat(i + 1) * TagPaletteView.rowH, width: bounds.width, height: TagPaletteView.rowH))
            return el
        }
    }
}
