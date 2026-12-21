import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [tagui] Settings › Tags: the whole catalogue, lightly managed. Double-click a name to rename; the dot recolors;
// the row's menu moves a tag to another category, merges it into another tag, or deletes it. Everything undoes
// with ⌘Z (and the toast's Undo). No training, no review queues: tagging is the DJ's own.

@MainActor enum TagMS {
    static var title: String { L("tm2.title", en: "Tags") }
    static var sub: String { L("tm2.sub", en: "Your tags, by category. Double-click a name to rename it. Tag tracks anywhere: right-click › Add Tag, or select and press ⌘T.") }
    static var newPh: String { L("tm2.newPh", en: "New tag") }
    static var add: String { L("tm2.add", en: "Add") }
    static var moveTo: String { L("tm2.moveTo", en: "Move to") }
    static var mergeInto: String { L("tm2.mergeInto", en: "Merge into") }
    static var delete: String { L("tm2.delete", en: "Delete") }
    static var color: String { L("tm2.color", en: "Color") }
    static var noColor: String { L("tm2.noColor", en: "Automatic") }
    static func deleted(_ t: String, _ n: Int) -> String { L("tm2.deleted", en: "Deleted {t} (from {n} tracks)", ["t": t, "n": n]) }
    static func merged(_ a: String, _ b: String) -> String { L("tm2.merged", en: "Merged {a} into {b}", ["a": a, "b": b]) }
    static func renamed(_ a: String) -> String { L("tm2.renamed", en: "Renamed to {a}", ["a": a]) }
    static func moved(_ a: String, _ c: String) -> String { L("tm2.moved", en: "Moved {a} to {c}", ["a": a, "c": c]) }
    static var actionsHelp: String { L("tm2.actionsHelp", en: "Move, merge or delete (⌘Z undoes)") }
}

struct TagsSettingsSection: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        let s = app.tags
        VStack(alignment: .leading, spacing: Tokens.s3) {
            SyncHead(TagMS.title)
            Text(TagMS.sub).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            ForEach(s.categories) { c in
                TagCategoryBlock(category: c)
            }
        }
        .uiAnchor("settings.tags")
    }
}

private struct TagCategoryBlock: View {
    let category: TagCategory
    @Environment(AppModel.self) private var app
    @State private var newName = ""

    var body: some View {
        let s = app.tags
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(category.name).labelStyle(10, color: Tokens.muted, tracking: 1.4)
                Spacer()
                TextField(TagMS.newPh, text: $newName).textFieldStyle(.plain).font(Typo.body(12))
                    .frame(width: 140).padding(.horizontal, 6).frame(height: 22).background(Tokens.hover)
                    .onSubmit(create)
                FlatButton(TagMS.add, icon: "plus", compact: true, action: create).disabled(newName.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            Hairline(color: Tokens.lineSoft)
            // [aksearch] One AppKit view draws the chips (a SwiftUI FlowLayout of 300 chips took ~150 ms per layout pass).
            TagChipGrid(app: app, tags: s.tags(in: category.id), revision: s.revision)
            .padding(.vertical, 4)
        }
    }

    private func create() {
        let n = newName
        newName = ""
        Task { _ = await app.tags.create(name: n, category: category.id) }
    }
}

/// [aksearch] The chips of one category, drawn by one AppKit view (`TagChipGridView`): dot (click: colour), name
/// (double-click: rename in place), count, ⋯ (native menu: move, merge, delete). Same look as the SwiftUI chips.
struct TagChipGrid: NSViewRepresentable {
    let app: AppModel
    let tags: [TagInfo]
    let revision: Int
    func makeNSView(context: Context) -> TagChipGridView { let v = TagChipGridView(); v.app = app; v.set(tags); return v }
    func updateNSView(_ v: TagChipGridView, context: Context) { v.app = app; v.set(tags) }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView v: TagChipGridView, context: Context) -> CGSize? {
        let w = proposal.width.flatMap { $0.isFinite ? $0 : nil } ?? 600
        return CGSize(width: w, height: v.height(for: w))
    }
}

/// Undoable tag actions (Settings › Tags).
@MainActor struct TagManageActions {
    let app: AppModel
    private var undo: @MainActor () -> Void { { [weak app] in app?.undoManager.undo() } }
    func recolor(_ t: TagInfo, _ hex: String) { Task { await app.tags.update(t.id, color: hex) } }
    func rename(_ t: TagInfo, _ name: String) {
        let n = name.trimmingCharacters(in: .whitespaces)
        guard !n.isEmpty, n != t.name else { return }
        Task { if await app.tags.update(t.id, name: n) { app.toasts.show(TagMS.renamed(n), undo: undo) } }
    }
    func move(_ t: TagInfo, _ c: TagCategory) {
        Task { if await app.tags.update(t.id, category: c.id) { app.toasts.show(TagMS.moved(t.name, c.name), undo: undo) } }
    }
    func merge(_ t: TagInfo, into o: TagInfo) {
        Task { if await app.tags.merge(t.id, into: o.id) { app.toasts.show(TagMS.merged(t.name, o.name), undo: undo) } }
    }
    func delete(_ t: TagInfo) {
        let n = app.tags.count(of: t.id)
        Task { if await app.tags.delete(t.id) { app.toasts.show(TagMS.deleted(t.name, n), undo: undo) } }
    }
    func menu(_ t: TagInfo) -> [TrackMenuItem] {
        let s = app.tags
        let move: [TrackMenuItem] = s.categories.filter { $0.id != t.category }.map { c in .action(c.name) { self.move(t, c) } }
        let merge: [TrackMenuItem] = s.categories.compactMap { c in
            let others = s.tags(in: c.id).filter { $0.id != t.id }
            return others.isEmpty ? nil : .submenu(c.name, others.map { o in .action(o.name) { self.merge(t, into: o) } })
        }
        return [.submenu(TagMS.moveTo, move), .submenu(TagMS.mergeInto, merge), .divider, .action(TagMS.delete) { self.delete(t) }]
    }
}

@MainActor final class TagChipGridView: NSView, NSTextFieldDelegate {
    weak var app: AppModel?
    private var tags: [TagInfo] = []
    private var key: [String] = []
    private struct Chip { var dot: NSRect; var name: NSRect; var count: NSRect; var more: NSRect; var frame: NSRect }
    private var chips: [Chip] = []
    private var laidFor: CGFloat = -1
    private var editor: NSTextField?
    private var editing: Int?
    private var popover: NSPopover?
    static let nameFont = Typo.nsBody(12)
    static let countFont = Typo.nsMono(10)
    static let spacing: CGFloat = 6, h: CGFloat = 24

    override var isFlipped: Bool { true }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override init(frame: NSRect) { super.init(frame: frame); wantsLayer = true; layerContentsRedrawPolicy = .onSetNeedsDisplay }
    required init?(coder: NSCoder) { fatalError() }

    func set(_ t: [TagInfo]) {
        guard let app else { return }
        let k = t.map { "\($0.id)|\($0.name)|\($0.color ?? "")|\(app.tags.count(of: $0.id))" }
        guard k != key else { return }
        key = k
        tags = t
        laidFor = -1
        rebuildAX()
        needsDisplay = true
    }

    private func countText(_ t: TagInfo) -> String { (app?.tags.count(of: t.id) ?? 0).formatted() }
    private func width(_ s: String, _ f: NSFont) -> CGFloat { ceil((s as NSString).size(withAttributes: [.font: f]).width) }

    /// Flow layout (FlowLayout(spacing: 6) of the SwiftUI chips): HStack(spacing 5) { dot 9, name, count, ⋯ 14 },
    /// padding 6, height 24.
    private func layoutChips(_ w: CGFloat) {
        guard w != laidFor else { return }
        laidFor = w
        var x: CGFloat = 0, y: CGFloat = 0
        chips = tags.map { t in
            let nw = min(width(t.name, Self.nameFont), 400), cw = width(countText(t), Self.countFont)
            let cwid = 6 + 9 + 5 + nw + 5 + cw + 5 + 14 + 6
            if x > 0, x + cwid > w { x = 0; y += Self.h + Self.spacing }
            let f = NSRect(x: x, y: y, width: cwid, height: Self.h)
            var cx = f.minX + 6
            let dot = NSRect(x: cx, y: f.midY - 4.5, width: 9, height: 9); cx += 9 + 5
            let name = NSRect(x: cx, y: f.minY, width: nw, height: Self.h); cx += nw + 5
            let count = NSRect(x: cx, y: f.minY, width: cw, height: Self.h); cx += cw + 5
            let more = NSRect(x: cx, y: f.minY + 3, width: 14, height: 18)
            x += cwid + Self.spacing
            return Chip(dot: dot, name: name, count: count, more: more, frame: f)
        }
    }

    func height(for w: CGFloat) -> CGFloat {
        layoutChips(w)
        return chips.last.map { $0.frame.maxY } ?? 0
    }

    override func layout() {
        super.layout()
        layoutChips(bounds.width)
        removeAllToolTips()
        for c in chips { addToolTip(c.dot.insetBy(dx: -3, dy: -3), owner: TagMS.color as NSString, userData: nil); addToolTip(c.more, owner: TagMS.actionsHelp as NSString, userData: nil) }
        rebuildAX()
    }

    // [aksearch] Drawn once into an image the layer keeps (contents set by us are not purged while Settings is hidden):
    // AppKit dropped a drawn view's backing store behind another screen and re-rasterised all chips on every revisit.
    override var wantsUpdateLayer: Bool { true }
    private var cacheKey: (k: [String], w: CGFloat, s: CGFloat, edit: Int?)?
    override func updateLayer() {
        guard let layer else { return }
        let s = window?.backingScaleFactor ?? 2
        if let c = cacheKey, c.k == key, c.w == bounds.width, c.s == s, c.edit == editing, layer.contents != nil { return }
        cacheKey = (key, bounds.width, s, editing)
        guard bounds.width > 0, bounds.height > 0 else { layer.contents = nil; return }
        let img = NSImage(size: bounds.size, flipped: true) { [weak self] r in self?.drawChips(r); return true }
        layer.contents = img.cgImage(forProposedRect: nil, context: nil, hints: [.ctm: AffineTransform(scale: s)])
        layer.contentsScale = s
        layer.contentsGravity = .topLeft
    }

    private func drawChips(_ dirtyRect: NSRect) {
        layoutChips(bounds.width)
        let ell = NSImage(systemSymbolName: "ellipsis", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 9, weight: .semibold))
        for (k, c) in chips.enumerated() where c.frame.intersects(dirtyRect) {
            let t = tags[k]
            NSTokens.hover.setFill(); c.frame.fill()
            TagsUI.color(t).setFill(); NSBezierPath(ovalIn: c.dot).fill()
            if editing != k {
                let a = NSAttributedString(string: t.name, attributes: [.font: Self.nameFont, .foregroundColor: NSTokens.text])
                let s = a.size()
                a.draw(with: NSRect(x: c.name.minX, y: (c.name.midY - s.height / 2).rounded(), width: c.name.width, height: s.height), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
            }
            let n = NSAttributedString(string: countText(t), attributes: [.font: Self.countFont, .foregroundColor: NSTokens.faint])
            let ns = n.size()
            n.draw(at: NSPoint(x: c.count.minX, y: (c.count.midY - ns.height / 2).rounded()))
            if let ell {
                let s = ell.size
                tinted(ell, NSTokens.faint).draw(in: NSRect(x: c.more.midX - s.width / 2, y: c.more.midY - s.height / 2, width: s.width, height: s.height))
            }
        }
    }

    private func chip(at p: NSPoint) -> Int? { chips.firstIndex { $0.frame.contains(p) } }

    override func mouseDown(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        guard let k = chip(at: p), let app else { return super.mouseDown(with: e) }
        let c = chips[k], t = tags[k]
        if c.dot.insetBy(dx: -3, dy: -6).contains(p) { showColors(k); return }
        if c.more.insetBy(dx: -2, dy: -3).contains(p) {
            SummitMenu.popUp(TagManageActions(app: app).menu(t), in: self, at: NSPoint(x: c.more.minX, y: c.more.maxY)); return
        }
        if e.clickCount == 2, c.name.contains(p) { beginRename(k) }
    }

    private func showColors(_ k: Int) {
        guard let app else { return }
        let t = tags[k], acts = TagManageActions(app: app)
        let pop = NSPopover()
        pop.behavior = .transient
        let close = { [weak pop] in pop?.performClose(nil) }
        pop.contentViewController = NSHostingController(rootView:
            HStack(spacing: 6) {
                ForEach(TrackTagChips.tagPalette, id: \.name) { c in
                    Button { acts.recolor(t, String(format: "#%06X", c.hex)); close() } label: {
                        Circle().fill(Color(nsColor: TrackTagChips.color(hex: String(format: "%06X", c.hex), id: 0))).frame(width: 16, height: 16)
                    }
                    .buttonStyle(.plain).tip(c.name)
                }
                FlatButton(TagMS.noColor, kind: .ghost, compact: true) { acts.recolor(t, ""); close() }
            }
            .padding(Tokens.s2))
        pop.show(relativeTo: chips[k].dot, of: self, preferredEdge: .maxY)
        popover = pop
    }

    private func beginRename(_ k: Int) {
        endRename(commit: false)
        let f = NSTextField(string: tags[k].name)
        f.isBordered = false; f.drawsBackground = false; f.focusRingType = .none
        f.font = Self.nameFont; f.textColor = NSTokens.text
        f.delegate = self
        let c = chips[k]
        f.frame = NSRect(x: c.name.minX, y: c.frame.minY + 4, width: 130, height: 16)
        addSubview(f)
        editor = f; editing = k
        window?.makeFirstResponder(f)
        needsDisplay = true
    }
    private func endRename(commit: Bool) {
        guard let f = editor, let k = editing else { return }
        editor = nil; editing = nil
        if commit, let app, tags.indices.contains(k) { TagManageActions(app: app).rename(tags[k], f.stringValue) }
        f.removeFromSuperview()
        needsDisplay = true
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        if sel == #selector(NSResponder.insertNewline(_:)) { endRename(commit: true); return true }
        if sel == #selector(NSResponder.cancelOperation(_:)) { endRename(commit: false); return true }
        return false
    }
    func controlTextDidEndEditing(_ n: Notification) { endRename(commit: false) }

    // Accessibility: one element per chip (name, count); press opens its actions menu.
    private func rebuildAX() {
        setAccessibilityElement(false)
        setAccessibilityChildren(chips.indices.map { k in
            let el = NSAccessibilityElement()
            el.setAccessibilityRole(.button)
            el.setAccessibilityLabel("\(tags[k].name), \(countText(tags[k]))")
            el.setAccessibilityFrameInParentSpace(chips[k].frame)
            el.setAccessibilityParent(self)
            return el
        })
    }
}

extension NSColor {
    /// "#RRGGBB" (sRGB).
    var hexString: String {
        let c = usingColorSpace(.sRGB) ?? self
        return String(format: "#%02X%02X%02X", Int(c.redComponent * 255), Int(c.greenComponent * 255), Int(c.blueComponent * 255))
    }
}
