import AppKit
import PerformEngine
import SummitKit
import SummitUI

/// [akdecks] Every Summit function with the controls bound to it per deck, as an NSTableView of drawn rows (no
/// subviews per row): click a cell then move a control to learn it, × (on hover) removes a control.
@MainActor final class CKFunctionsView: PKView, NSTableViewDataSource, NSTableViewDelegate {
    var model: CtlModel { CtlModel.shared }
    enum Item {
        case group(String)
        case row(CtlFunctionTable.Row)
        case unmapped([ControllerUnmapped])
    }
    private(set) var items: [Item] = []
    private let title = CK.caps(CtlS.functions, 9.5)
    /// [units] Which two decks the columns are.
    let decks = PKSegmented(["1 2", "3 4"])
    private let help = CKWrap(CtlS.functionsHelp, font: PKFont.body(10.5), color: PKColor.faint, lines: 2)
    private let armed = PKLabel(CtlS.learnArmed, font: PKFont.body(11.5, .medium), color: PKColor.sign)
    private let cancel = PKFlatButton(CtlS.cancel, kind: .outline) { CtlModel.shared.cancelLearn() }
    private let line = PKHairline(PKColor.lineSoft)
    let table = CKTableView()
    private let scroll: NSScrollView
    private var unmappedOpen = false
    private var rowsKey: [String] = []
    private var unmappedKey: [ControllerUnmapped]?

    static let groupH: CGFloat = 10 + PKFont.lineHeight(PKFont.label(9)) + 3
    static let rowH: CGFloat = 26

    override init(frame: NSRect) {
        // Two columns: the function's name (FastRowView draws it: 16 pt in, cut at 220) and its cells (drawn by the row).
        let name = NSTableColumn(identifier: CKFnRowView.nameColumn)
        name.width = Tokens.s4 + 220 + Tokens.s4
        name.resizingMask = []
        let col = NSTableColumn(identifier: .init("f"))
        col.resizingMask = .autoresizingMask
        table.addTableColumn(name)
        table.addTableColumn(col)
        table.headerView = nil
        table.intercellSpacing = .zero
        table.backgroundColor = .clear
        table.selectionHighlightStyle = .none
        table.gridStyleMask = []
        table.style = .plain
        table.focusRingType = .none
        table.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        table.usesAutomaticRowHeights = false
        table.allowsColumnReordering = false
        table.setAccessibilityLabel(CtlS.functions)
        scroll = CKScroll.make(table)
        scroll.contentInsets = NSEdgeInsets(top: 0, left: 0, bottom: Tokens.s4, right: 0)
        super.init(frame: frame)
        layerContentsRedrawPolicy = .never
        table.dataSource = self
        table.delegate = self
        // Rows one screen ahead made and drawn while the list is idle; their names typeset off the main thread.
        FastRowPrefetch.attach(table) { [weak self] i in
            guard let self, i < self.items.count, case .row(let r) = self.items[i] else { return [] }
            return [CKFnRowView.nameCell(r.title)]
        }
        help.uiAnchor("ctl.functionsHelp")
        table.uiAnchor("ctl.functions", fit: false)
        decks.uiAnchor("ctl.decks")
        decks.setAccessibilityLabel(CtlS.learnDecks)
        decks.onPick = { CtlModel.shared.deckPair = $0 }
        [title, decks, help, armed, cancel, line, scroll].forEach(addSubview)
    }
    required init?(coder: NSCoder) { fatalError() }

    static func helpText(_ audio: Bool) -> String {
        audio ? CtlS.functionsHelp : L("ctl.functions.readonly", en: "Start audio to learn or edit bindings.")
    }

    /// The function list (rebuilt when the actions or the unmapped list change).
    func refreshRows() {
        let acts = model.actions
        let un = model.shownMap?.unmapped
        let key = acts.map(\.id)
        guard key != rowsKey || un != unmappedKey else { return }
        rowsKey = key; unmappedKey = un
        var it: [Item] = []
        for g in Self.groups(acts) {
            it.append(.group(g.0))
            it += g.1.map { .row($0) }
        }
        if let un, !un.isEmpty { it.append(.unmapped(un)) }
        items = it
        table.reloadData()
    }

    /// The idle build's first visible passes: the list cut to this height, so the table makes and draws its rows a
    /// band per pass (it makes them only once on screen; 23 rows in one pass were 11 ms).
    var revealLimit: CGFloat? { didSet { if revealLimit != oldValue { needsLayout = true; layoutSubtreeIfNeeded() } } }

    /// Bindings / learning changed: redraw the rows on screen (no reload).
    func refreshCells() {
        _ = model.shownMap?.inputs
        _ = model.shownMap?.routing
        help.set(Self.helpText(model.audioOn))
        decks.selected = min(1, max(0, model.deckPair))
        let learning = model.learning
        show(armed, learning != nil); show(cancel, learning != nil)
        needsLayout = true
        table.enumerateAvailableRowViews { rv, _ in (rv as? CKFnRowView)?.refresh() }
    }

    /// `CtlFunctionTable.rows`: per group, a row per function (indexed / beat / semitone / mode variants spelled out).
    static func groups(_ actions: [ControllerAction]) -> [(String, [CtlFunctionTable.Row])] {
        typealias Row = CtlFunctionTable.Row
        var groups: [(String, [Row])] = []
        for a in actions where a.id != "none" && a.id != "ignore" {
            let name = a.en
            var rs: [Row] = []
            func p(_ k: String, _ v: Double) -> ControllerJSON { .object([k: .number(v)]) }
            switch a.param {
            case "index": rs = (0..<8).map { Row(action: a, params: p("index", Double($0)), title: "\(name) \($0 + 1)") }
            case "beats":
                let vals: [Double] = a.id == "deck.beat_jump" ? [-4, -1, 1, 4] : [1, 2, 4, 8, 16]
                rs = vals.map { Row(action: a, params: p("beats", $0), title: "\(name) \($0 == $0.rounded() ? String(Int($0)) : String($0))") }
            case "semitones": rs = [-1.0, 1.0, 0.0].map { Row(action: a, params: p("semitones", $0), title: "\(name) \($0 > 0 ? "+" : "")\(Int($0))") }
            case "mode":
                rs = [("auto", "scratch / nudge"), ("nudge", "nudge"), ("seek", "seek")].map {
                    Row(action: a, params: .object(["mode": .string($0.0)]), title: "\(name) (\($0.1))")
                }
            default: rs = [Row(action: a, params: nil, title: name)]
            }
            if let i = groups.firstIndex(where: { $0.0 == a.group }) { groups[i].1 += rs } else { groups.append((a.group, rs)) }
        }
        return groups
    }

    // MARK: layout

    override func layout() {
        super.layout()
        let w = bounds.width, pad = Tokens.s4
        // HStack: title, help (≤ 2 lines), Spacer, [armed, Cancel]; min 32 high + 2 pt above and below
        var right = w - pad
        if !cancel.isHidden {
            right -= cancel.idealWidth
            right -= 8 + armed.ideal.width
        }
        let tw = title.ideal.width
        let hx = pad + tw + 12 + decks.idealWidth + 12
        let hw = max(0, (cancel.isHidden ? right : right - 8) - hx)
        let natural = PKFont.width(help.stringValue, help.font!)
        let helpW = min(natural, hw)
        let hh = help.height(for: helpW)
        let headH = max(32, hh, title.ideal.height, cancel.isHidden ? 0 : cancel.idealHeight) + 4
        let mid = headH / 2
        title.put(x: pad, midY: mid)
        place(decks, CGRect(x: pad + tw + 12, y: mid - decks.idealHeight / 2, width: decks.idealWidth, height: decks.idealHeight))
        help.put(x: hx, y: (mid - hh / 2).rounded(), width: helpW)
        if !cancel.isHidden {
            place(cancel, CGRect(x: w - pad - cancel.idealWidth, y: mid - cancel.idealHeight / 2, width: cancel.idealWidth, height: cancel.idealHeight))
            armed.put(x: cancel.frame.minX - 8 - armed.ideal.width, midY: mid)
        }
        let px = PKHairline.px(self)
        place(line, CGRect(x: 0, y: headH, width: w, height: px))
        let full = max(0, bounds.height - headH - px)
        place(scroll, CGRect(x: 0, y: headH + px, width: w, height: min(full, revealLimit ?? full)))
    }

    // MARK: table

    func numberOfRows(in tableView: NSTableView) -> Int { items.count }
    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        switch items[row] {
        case .group: return Self.groupH
        case .row: return Self.rowH
        case .unmapped(let un): return CKUnmappedRowView.height(un, open: unmappedOpen, width: table.bounds.width)
        }
    }
    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? { nil }
    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool { false }
    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        switch items[row] {
        case .group(let g):
            let v = tableView.makeView(withIdentifier: CKGroupRowView.id, owner: nil) as? CKGroupRowView ?? CKGroupRowView()
            v.identifier = CKGroupRowView.id
            v.title = g.uppercased()
            return v
        case .row(let r):
            let v = tableView.makeView(withIdentifier: CKFnRowView.id, owner: nil) as? CKFnRowView ?? CKFnRowView()
            v.identifier = CKFnRowView.id
            v.configure(r)
            return v
        case .unmapped(let un):
            let v = CKUnmappedRowView()
            v.configure(un, open: unmappedOpen) { [weak self] in
                guard let self else { return }
                self.unmappedOpen.toggle()
                self.table.noteHeightOfRows(withIndexesChanged: IndexSet(integer: row))
                self.table.reloadData(forRowIndexes: IndexSet(integer: row), columnIndexes: IndexSet(integer: 0))
            }
            return v
        }
    }
}

/// The table: no selection, rows handle their own clicks.
@MainActor final class CKTableView: NSTableView {
    override var acceptsFirstResponder: Bool { false }
    override func validateProposedFirstResponder(_ r: NSResponder, for event: NSEvent?) -> Bool { true }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
}

/// A group caption (TRANSPORT, TEMPO …): 10 pt above, 3 below.
@MainActor final class CKGroupRowView: FastRowView {
    // Drawn into the row's own layer contents (kept while the screen is hidden: `PKKeptDraw`). Redrawn only when its
    // content or size changed: the table marks every row dirty the first time it is on screen (23 redraws, 11 ms).
    var version = 0
    private var drawnKey = ""
    private var stretch: CGFloat { CK.rowStretch }
    private var key: String { "\(min(bounds.width, stretch + 4 + Tokens.s4))|\(bounds.height)|\(version)|\(effectiveAppearance.name.rawValue)" }
    var keptDirty: Bool { key != drawnKey || layer?.contents == nil }
    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        let key = self.key
        guard key != drawnKey || layer?.contents == nil else { return }
        PKKeptDraw.render(self, stretch: stretch, margin: Tokens.s4)
        drawnKey = key
    }
    override func setFrameSize(_ s: NSSize) { let c = s != frame.size; super.setFrameSize(s); if c { needsDisplay = true } }
    static let id = NSUserInterfaceItemIdentifier("ck.group")
    var title = "" { didSet { if title != oldValue { version += 1; needsDisplay = true; setAccessibilityLabel(title) } } }
    override var isFlipped: Bool { true }
    override init(frame: NSRect) {
        super.init(frame: frame); canDrawSubviewsIntoLayer = false
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func drawBackground(in r: NSRect) {}
    override func drawSelection(in r: NSRect) {}
    override func draw(_ r: NSRect) {
        let f = PKFont.label(9)
        PKDraw.text(title, f, color: PKColor.faint, kern: 1.4, x: Tokens.s4, midY: 10 + PKFont.lineHeight(f) / 2)
    }
}

/// One function: its name (220 pt, a `FastRowView` cell: CTLine cached per title), then A / B cells (190 pt each) or
/// one Global cell (380 pt), drawn by the row. Hover a cell: + or the × per control; click: learn. No subviews.
@MainActor final class CKFnRowView: FastRowView {
    // Drawn into the row's own layer contents (kept while the screen is hidden: `PKKeptDraw`). Redrawn only when its
    // content or size changed: the table marks every row dirty the first time it is on screen (23 redraws, 11 ms).
    var version = 0
    private var drawnKey = ""
    private var stretch: CGFloat { CK.rowStretch }
    private var key: String { "\(min(bounds.width, stretch + 4 + Tokens.s4))|\(bounds.height)|\(version)|\(effectiveAppearance.name.rawValue)" }
    var keptDirty: Bool { key != drawnKey || layer?.contents == nil }
    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        let key = self.key
        guard key != drawnKey || layer?.contents == nil else { return }
        PKKeptDraw.render(self, stretch: stretch, margin: Tokens.s4)
        drawnKey = key
    }
    override func setFrameSize(_ s: NSSize) { let c = s != frame.size; super.setFrameSize(s); if c { needsDisplay = true } }
    static let id = NSUserInterfaceItemIdentifier("ck.fn")
    static let nameColumn = NSUserInterfaceItemIdentifier("ck.fn.name")
    static let nameFont = PKFont.body(12)
    static func nameCell(_ title: String) -> FastRowView.Cell {
        FastRowView.Cell(column: nameColumn, text: title, font: nameFont, color: PKColor.text, pad: Tokens.s4, textInset: 0,
                         centredBox: PKFont.lineHeight(nameFont))
    }
    private var tips: [(CGRect, String)] = []
    override func view(_ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint, userData data: UnsafeMutableRawPointer?) -> String {
        tips.first { $0.0.contains(point) }?.1 ?? super.view(view, stringForToolTip: tag, point: point, userData: data)
    }
    var model: CtlModel { CtlModel.shared }
    private(set) var row: CtlFunctionTable.Row?
    private var hover: Int?   // cell index
    private struct Slot {
        var deck: Int?
        var title: String
        var rect: CGRect
        var bound: [ControllerBinding]
        var armed: Bool
        var chips: [(CGRect, ControllerBinding, CGRect?)] = []   // binding text box, binding, × box
    }
    private var slots: [Slot] = []
    private var cellAX: [CKCellAX] = []

    override var isFlipped: Bool { true }
    override init(frame: NSRect) {
        super.init(frame: frame); canDrawSubviewsIntoLayer = false
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func drawBackground(in r: NSRect) {}
    override func drawSelection(in r: NSRect) {}

    func configure(_ r: CtlFunctionTable.Row) {
        if row?.id != r.id { hover = nil }
        row = r
        setAccessibilityLabel(r.title)
        cells = [Self.nameCell(r.title)]
        refresh()
    }

    static let cellFont = PKFont.label(9)
    static let midiFont = CK.mono(10.5)

    /// Re-reads the bindings / learn state and redraws.
    func refresh() {
        guard let r = row else { return }
        let learning = model.learning
        let pad = Tokens.s4
        var x = pad + 220
        let pair = min(1, max(0, model.deckPair))
        let defs: [(Int?, String, CGFloat)] = r.action.deck ? [0, 1].map { d in let k = pair * 2 + d; return (k, performDeckLetter(k), 190) } : [(nil, CtlS.global, 380)]
        slots = defs.map { d in
            let rect = CGRect(x: x, y: 0, width: d.2, height: CKFunctionsView.rowH)
            x += d.2
            let armed = learning.map { $0.action == r.action.id && $0.deck == d.0 && ($0.params ?? .null) == (r.params ?? .null) } ?? false
            return Slot(deck: d.0, title: d.1, rect: rect, bound: model.bindings(r.action.id, deck: d.0, params: r.params), armed: armed)
        }
        // Redrawn only when what it shows changed (a refresh of every row follows any map change).
        let sig = slots.map { "\($0.armed)|\($0.title)|" + $0.bound.map { chipText($0) + ($0.label ?? "") }.joined(separator: ",") }.joined(separator: ";") + "\(r.id)|\(hover ?? -1)"
        guard sig != shownSig else { return }
        shownSig = sig
        layoutChips()
        rebuildTips()
        cellAX = []
        version += 1; needsDisplay = true
    }
    private var shownSig = ""

    private func titleW(_ s: String) -> CGFloat { max(14, PKFont.width(s, Self.cellFont)) }
    private func chipText(_ b: ControllerBinding) -> String { (b.layer == "shift" ? "⇧ " : "") + b.midi + (b.lsb != nil ? "+" : "") }
    private static let xSize: CGSize = PKFont.symbol("xmark", 7, .bold)?.size ?? CGSize(width: 7, height: 7)

    private func layoutChips() {
        for i in slots.indices {
            var x = slots[i].rect.minX + 6 + titleW(slots[i].title) + 4
            slots[i].chips = []
            guard !slots[i].armed else { continue }
            for b in slots[i].bound {
                let tw = PKFont.width(chipText(b), Self.midiFont)
                let tr = CGRect(x: x, y: 0, width: tw, height: CKFunctionsView.rowH)
                x += tw
                var xr: CGRect?
                if hover == i {
                    x += 2
                    xr = CGRect(x: x, y: 0, width: Self.xSize.width, height: CKFunctionsView.rowH)
                    x += Self.xSize.width
                }
                slots[i].chips.append((tr, b, xr))
                x += 4
            }
        }
    }

    override func draw(_ dirty: NSRect) {
        super.draw(dirty)   // the name
        let pad = Tokens.s4, h = bounds.height
        for (i, c) in slots.enumerated() {
            let hov = hover == i
            if c.armed { PKColor.sign.withAlphaComponent(0.18).setFill(); c.rect.fill() }
            else if hov { PKColor.tint(0.05).setFill(); c.rect.fill() }
            NSGraphicsContext.saveGraphicsState()
            c.rect.clip()
            let tx = c.rect.minX + 6
            // `.fixedSize().frame(minWidth: 14)`: centred in at least 14 pt
            PKDraw.text(c.title, Self.cellFont, color: PKColor.faint, x: tx + ((titleW(c.title) - PKFont.width(c.title, Self.cellFont)) / 2).rounded(), midY: h / 2)
            let cx = tx + titleW(c.title) + 4
            if c.armed {
                CK.draw(CtlS.learnArmed, PKFont.body(10.5, .medium), PKColor.sign, in: CGRect(x: cx, y: 0, width: c.rect.maxX - 6 - cx, height: h))
            } else if c.bound.isEmpty {
                PKDraw.text(hov ? "+" : "—", PKFont.body(11), color: hov ? PKColor.tube : PKColor.faint, x: cx, midY: h / 2)
            } else {
                for (tr, b, xr) in c.chips {
                    PKDraw.text(chipText(b), Self.midiFont, color: PKColor.tube, x: tr.minX, midY: h / 2)
                    if let xr { PKDraw.symbol("xmark", 7, .bold, color: PKColor.muted, center: CGPoint(x: xr.midX, y: h / 2)) }
                }
            }
            NSGraphicsContext.restoreGraphicsState()
        }
        // bottom hairline (lineSoft), across the padded row
        PKColor.lineSoft.setFill()
        let px = PKHairline.px(self)
        CGRect(x: pad, y: h - px, width: max(0, (PKKeptDraw.width ?? bounds.width) - 2 * pad), height: px).fill()
    }

    // MARK: mouse

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        for t in trackingAreas where t.owner === self { removeTrackingArea(t) }
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeInActiveApp, .inVisibleRect], owner: self))
    }
    private func cellAt(_ p: CGPoint) -> Int? { slots.firstIndex { $0.rect.contains(CGPoint(x: p.x, y: min(p.y, $0.rect.midY))) } }
    private func setHover(_ i: Int?) {
        guard i != hover else { return }
        hover = i
        layoutChips()
        rebuildTips()
        version += 1; needsDisplay = true
    }
    override func mouseEntered(with e: NSEvent) { setHover(cellAt(convert(e.locationInWindow, from: nil))) }
    override func mouseMoved(with e: NSEvent) { setHover(cellAt(convert(e.locationInWindow, from: nil))) }
    override func mouseExited(with e: NSEvent) { setHover(nil) }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        guard bounds.contains(p), let i = cellAt(p) else { return }
        click(i, at: p)
    }
    private func click(_ i: Int, at p: CGPoint?) {
        guard let r = row else { return }
        let c = slots[i]
        if let p, let hit = c.chips.first(where: { $0.2?.insetBy(dx: -3, dy: 0).contains(p) == true }) {
            model.remove(hit.1)
            return
        }
        model.learn(r.action, deck: c.deck, params: r.params)
    }

    // MARK: tooltips (each control's label)

    private func rebuildTips() {
        removeAllToolTips()
        tips = []
        for c in slots {
            for (tr, b, _) in c.chips where !(b.label ?? "").isEmpty {
                tips.append((tr, b.label ?? ""))
                addTip(tr)
            }
        }
    }
    override func layout() {
        super.layout()   // FastRowView's row tooltip (none here): ours instead
        rebuildTips()
    }

    // MARK: accessibility: a button per cell (press = learn), its controls as the value

    override func accessibilityChildren() -> [Any]? {
        let names = super.accessibilityChildren() ?? []
        if cellAX.isEmpty {
            cellAX = slots.indices.map { i in
                let c = slots[i]
                let e = CKCellAX()
                e.setAccessibilityParent(self)
                e.setAccessibilityRole(.button)
                e.setAccessibilityLabel("\(row?.title ?? "") \(c.title)")
                e.setAccessibilityValue(c.armed ? CtlS.learnArmed : c.bound.isEmpty ? "—" : c.bound.map(chipText).joined(separator: ", "))
                e.setAccessibilityFrameInParentSpace(NSRect(x: c.rect.minX, y: 0, width: c.rect.width, height: bounds.height))
                e.press = { [weak self] in self?.click(i, at: nil) }
                return e
            }
        }
        return names + cellAX
    }
}

@MainActor final class CKCellAX: NSAccessibilityElement {
    var press: () -> Void = {}
    override func accessibilityPerformPress() -> Bool { press(); return true }
}

/// The map's unmapped functions (collapsed: a disclosure line; open: by reason).
@MainActor final class CKUnmappedRowView: NSTableRowView {
    private let head = CKDisclosure()
    private let body = CKWrap("", font: PKFont.body(10.5), color: PKColor.faint, selectable: true)
    override var isFlipped: Bool { true }
    override init(frame: NSRect) {
        super.init(frame: frame)
        [head, body].forEach(addSubview)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func drawBackground(in r: NSRect) {}
    override func drawSelection(in r: NSRect) {}

    static func text(_ un: [ControllerUnmapped]) -> NSAttributedString {
        let byReason = Dictionary(grouping: un, by: { $0.reason })
        let s = NSMutableAttributedString()
        for (i, k) in byReason.keys.sorted().enumerated() {
            if i > 0 { s.append(NSAttributedString(string: "\n")) }
            s.append(NSAttributedString(string: k + "\n", attributes: [.font: PKFont.body(10.5, .medium), .foregroundColor: PKColor.muted]))
            let fs = byReason[k]!
            s.append(NSAttributedString(string: fs.map(\.function).prefix(60).joined(separator: ", ") + (fs.count > 60 ? " …" : ""),
                                        attributes: [.font: PKFont.body(10.5), .foregroundColor: PKColor.faint]))
        }
        return s
    }
    static func height(_ un: [ControllerUnmapped], open: Bool, width: CGFloat) -> CGFloat {
        let headH: CGFloat = 12 + 20
        guard open else { return headH }
        let w = max(10, width - 2 * Tokens.s4 - 16)
        let r = text(un).boundingRect(with: CGSize(width: w, height: 100_000), options: [.usesLineFragmentOrigin])
        return headH + 4 + ceil(r.height) + 4
    }
    func configure(_ un: [ControllerUnmapped], open: Bool, toggle: @escaping () -> Void) {
        head.title = "\(CtlS.unmappedTitle) (\(un.count))".uppercased()
        head.open = open
        head.toggle = toggle
        body.attributedStringValue = Self.text(un)
        body.isHidden = !open
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let pad = Tokens.s4
        head.frame = CGRect(x: pad, y: 12, width: bounds.width - 2 * pad, height: 20)
        if !body.isHidden {
            let w = bounds.width - 2 * pad - 16
            body.frame = CGRect(x: pad + 16 - 2, y: 12 + 20 + 4, width: w + 4, height: bounds.height - 12 - 20 - 8)
        }
    }
}

/// DisclosureGroup's label: a chevron (turned down when open) and the caption.
@MainActor final class CKDisclosure: PKView {
    var title = "" { didSet { needsDisplay = true; setAccessibilityLabel(title) } }
    var open = false { didSet { needsDisplay = true; setAccessibilityExpanded(open) } }
    var toggle: () -> Void = {}
    override init(frame: NSRect) {
        super.init(frame: frame); keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.disclosureTriangle)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func draw(_ r: NSRect) {
        PKDraw.symbol(open ? "chevron.down" : "chevron.right", 9, .bold, color: PKColor.muted, center: CGPoint(x: 6, y: bounds.midY))
        PKDraw.text(title, PKFont.label(9), color: PKColor.faint, kern: 1.4, x: 16, midY: bounds.midY)
    }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) { if bounds.contains(convert(e.locationInWindow, from: nil)) { toggle() } }
    override func accessibilityPerformPress() -> Bool { toggle(); return true }
}
