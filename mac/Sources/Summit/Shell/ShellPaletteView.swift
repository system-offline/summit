import AppKit
import SummitUI

/// ⌘K: a text field and the commands, one view that draws the rows it shows. (It was SwiftUI: 20 ms to open.)
@MainActor final class ShellPaletteView: LKView, NSTextFieldDelegate {
    static let size = CGSize(width: 600, height: 480), rowH: CGFloat = 30, chrome: CGFloat = 48 + 28 + 2 + 2 * Tokens.s1
    /// As tall as its rows, up to `size`.
    static func height(rows: Int) -> CGFloat { min(size.height, chrome + CGFloat(max(1, rows)) * rowH) }

    private let m: ShellPaletteModel
    let field = NSTextField()
    private let box = LKView()
    private let icon = NSImageView()
    private let line1 = LKHairline(), line2 = LKHairline()
    private let hint = NSTextField(labelWithString: ShellPaletteS.hint)
    private let scroll = NSScrollView()
    let list: ShellPaletteList
    private var shownIDs: [String] = []
    private var shownCursor = -1

    init(m: ShellPaletteModel, run: @escaping (ShellCommand) -> Void) {
        self.m = m
        list = ShellPaletteList(m: m, run: run)
        super.init(frame: NSRect(origin: .zero, size: Self.size))
        // Solid: nothing of the screen shows through the text. The panel is see-through below the box.
        box.layer?.backgroundColor = (NSTokens.bg.blended(withFraction: 0.97, of: NSColor(srgbRed: 6 / 255, green: 12 / 255, blue: 30 / 255, alpha: 1)) ?? NSTokens.bg).cgColor
        box.layer?.borderColor = NSTokens.line.cgColor
        box.layer?.borderWidth = 1
        box.layer?.cornerRadius = Tokens.radiusLarge
        box.layer?.masksToBounds = true
        box.uiAnchor("cmd.palette")
        icon.image = LKText.symbol("command", 13, .medium)
        icon.contentTintColor = NSTokens.sign
        icon.setAccessibilityElement(false)
        field.isBordered = false; field.drawsBackground = false; field.focusRingType = .none
        field.font = Typo.nsBody(15); field.textColor = NSTokens.hi
        field.placeholderAttributedString = NSAttributedString(string: ShellPaletteS.prompt, attributes: [.foregroundColor: NSColor.placeholderTextColor, .font: Typo.nsBody(15)])
        field.cell?.isScrollable = true; field.cell?.wraps = false
        field.delegate = self
        field.setAccessibilityLabel(ShellPaletteS.prompt)
        hint.font = Typo.nsBody(11); hint.textColor = NSTokens.faint; hint.lineBreakMode = .byTruncatingTail
        scroll.drawsBackground = false; scroll.hasVerticalScroller = true; scroll.scrollerStyle = .overlay; scroll.autohidesScrollers = true
        scroll.contentInsets = NSEdgeInsets(top: Tokens.s1, left: 0, bottom: Tokens.s1, right: 0)
        scroll.automaticallyAdjustsContentInsets = false
        scroll.documentView = list
        addSubview(box)
        [icon, field, line1, scroll, line2, hint].forEach(box.addSubview)
        m.changed = { [weak self] in self?.follow() }
        follow()
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Shown: empty, at the top, typing goes to the field.
    func opened() {
        field.stringValue = m.query
        window?.makeFirstResponder(field)
        top()
    }
    private func top() { scroll.contentView.scroll(to: NSPoint(x: 0, y: -Tokens.s1)); scroll.reflectScrolledClipView(scroll.contentView) }

    private func follow() {
        if field.stringValue != m.query { field.stringValue = m.query }
        let ids = m.rows.map(\.id)
        if ids != shownIDs {
            let resized = Self.height(rows: ids.count) != Self.height(rows: shownIDs.count)
            shownIDs = ids
            shownCursor = m.cursor
            list.reload()
            if resized { needsLayout = true }
            place()
            top()
        } else {
            // The same commands (one may be on or off now): only what differs is drawn again.
            list.refresh()
            if m.cursor != shownCursor { shownCursor = m.cursor; list.scrollToVisible(list.rowRect(m.cursor)) }
        }
    }
    private func place() {
        let h = Self.height(rows: shownIDs.count), y: CGFloat = 49
        scroll.frame = NSRect(x: 0, y: y, width: Self.size.width, height: h - y - 29)
        list.frame = NSRect(x: 0, y: 0, width: Self.size.width, height: CGFloat(shownIDs.count) * Self.rowH)
    }
    override func layout() {
        super.layout()
        let w = Self.size.width, h = Self.height(rows: shownIDs.count)
        box.frame = NSRect(x: 0, y: 0, width: w, height: h)
        icon.frame = NSRect(x: Tokens.s4, y: 15, width: 18, height: 18)
        let fh = ceil(field.intrinsicContentSize.height)
        field.frame = NSRect(x: Tokens.s4 + 18 + Tokens.s3 - 2, y: ((48 - fh) / 2).rounded(), width: w - Tokens.s4 * 2 - 18 - Tokens.s3 + 2, height: fh)
        line1.frame = NSRect(x: 0, y: 48, width: w, height: line1.thickness)
        place()
        line2.frame = NSRect(x: 0, y: h - 29, width: w, height: line2.thickness)
        let hh = ceil(hint.intrinsicContentSize.height)
        hint.frame = NSRect(x: Tokens.s4 - 2, y: h - 28 + ((28 - hh) / 2).rounded(), width: w - Tokens.s4 * 2, height: hh)
        window?.invalidateShadow()
    }
    override func hitTest(_ p: NSPoint) -> NSView? { let v = super.hitTest(p); return v === self ? nil : v }

    func controlTextDidChange(_ n: Notification) { m.query = field.stringValue }
}

/// The rows: title, menu, keys.
@MainActor final class ShellPaletteList: LKView {
    private let m: ShellPaletteModel
    private let run: (ShellCommand) -> Void
    private struct Drawn: Equatable { var id: String, title: String, enabled: Bool, on: Bool }
    private var drawn: [Drawn] = []

    init(m: ShellPaletteModel, run: @escaping (ShellCommand) -> Void) {
        self.m = m; self.run = run
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        setAccessibilityElement(true)
        setAccessibilityRole(.list)
        setAccessibilityLabel(ShellPaletteS.menu)
    }
    required init?(coder: NSCoder) { fatalError() }

    func rowRect(_ i: Int) -> NSRect { NSRect(x: 0, y: CGFloat(i) * ShellPaletteView.rowH, width: max(bounds.width, ShellPaletteView.size.width), height: ShellPaletteView.rowH) }
    private func now() -> [Drawn] { m.rows.enumerated().map { Drawn(id: $1.id, title: $1.title, enabled: $1.enabled, on: $0 == m.cursor) } }
    func reload() { drawn = now(); needsDisplay = true }
    func refresh() {
        let n = now()
        guard n.count == drawn.count else { reload(); return }
        for i in n.indices where n[i] != drawn[i] { setNeedsDisplay(rowRect(i)) }
        drawn = n
    }

    override func draw(_ dirty: NSRect) {
        let h = ShellPaletteView.rowH, left = Tokens.s4, right = bounds.width - Tokens.s4
        let a = max(0, Int(dirty.minY / h)), b = min(m.rows.count, Int((dirty.maxY / h).rounded(.up)))
        guard a < b else { return }
        func y(_ i: Int, _ s: NSAttributedString) -> CGFloat { CGFloat(i) * h + ((h - s.size().height) / 2).rounded() }
        for i in a..<b {
            let c = m.rows[i]
            if i == m.cursor { NSTokens.selection.setFill(); rowRect(i).fill() }
            let keys = LKText.mono(c.keys, 12, NSTokens.muted), kw = ceil(keys.size().width)
            keys.draw(at: NSPoint(x: right - kw, y: y(i, keys)))
            let room = right - kw - Tokens.s2 - left
            let title = LKText.body(c.title, 13, c.enabled ? NSTokens.text : NSTokens.faint), tw = min(ceil(title.size().width), room)
            title.draw(with: NSRect(x: left, y: y(i, title), width: tw, height: h), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
            let group = LKText.body(c.group, 11, NSTokens.faint), gw = room - tw - Tokens.s3
            if gw > 20 { group.draw(with: NSRect(x: left + tw + Tokens.s3, y: y(i, group), width: gw, height: h), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine]) }
        }
    }

    private func pick(_ i: Int) { guard m.rows.indices.contains(i) else { return }; m.cursor = i; run(m.rows[i]) }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        if bounds.contains(p) { pick(Int(p.y / ShellPaletteView.rowH)) }
    }

    override func accessibilityChildren() -> [Any]? {
        m.rows.enumerated().map { i, c in
            let el = PaletteRowAX { [weak self] in self?.pick(i) }
            el.setAccessibilityRole(.button)
            el.setAccessibilityLabel([c.title, c.group, c.keys].filter { !$0.isEmpty }.joined(separator: ", "))
            el.setAccessibilityEnabled(c.enabled)
            el.setAccessibilitySelected(i == m.cursor)
            el.setAccessibilityParent(self)
            el.setAccessibilityFrameInParentSpace(NSRect(x: 0, y: bounds.height - CGFloat(i + 1) * ShellPaletteView.rowH, width: bounds.width, height: ShellPaletteView.rowH))
            return el
        }
    }
}

/// A drawn row as an accessibility element (⌘K, ⌘T).
final class PaletteRowAX: NSAccessibilityElement {
    private let press: @MainActor () -> Void
    init(_ press: @escaping @MainActor () -> Void) { self.press = press; super.init() }
    override func accessibilityPerformPress() -> Bool { MainActor.assumeIsolated { press() }; return true }
}
