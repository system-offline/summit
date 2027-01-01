import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// [aklight] The Light shows list as an NSTableView (cell reuse, no per-row SwiftUI views, no per-row hover state):
/// it scrolls at the display rate however many tracks the filter shows. Same rows as the old LazyVStack: state mark,
/// title / artist, deck letter, state or job %, hairline (or the job's progress bar). Click selects (timeline),
/// double-click loads it on a free deck, right-click = the track menu (native NSMenu built when it opens), drag to a
/// deck or playlist.
struct LightShowsTable: NSViewRepresentable {
    let rows: [Track]
    /// Changes whenever something a visible row shows changes (selection, show states, jobs, decks): the visible rows
    /// are refreshed in place, nothing is reloaded.
    let version: Int
    @Environment(AppModel.self) private var app

    func makeCoordinator() -> LightShowsTableController { LightShowsTableController() }

    func makeNSView(context: Context) -> NSScrollView {
        context.coordinator.app = app
        context.coordinator.update(rows: rows, version: version)
        return context.coordinator.scroll
    }

    func updateNSView(_ v: NSScrollView, context: Context) {
        context.coordinator.app = app
        context.coordinator.update(rows: rows, version: version)
    }

    /// SwiftUI never asks the table for its size.
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 300, height: proposal.height ?? 300)
    }
}

/// [aklight] The Light shows table and its rows: placed directly by the AppKit Lighting screen (`LightPanelView`), or
/// hosted by `LightShowsTable` in the SwiftUI composition.
@MainActor final class LightShowsTableController: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        weak var app: AppModel?
        let table = LightShowsTableView()
        let scroll = NSScrollView()
        var rows: [Track] = []
        var ids: [String] = []
        var lastVersion = -1
        var centered = false
        private var applyingSelection = false
        private var m: LightModel { LightModel.shared }
        private var hookRegistered = false

        deinit {
            let id = ObjectIdentifier(self)
            Task { @MainActor in PerformModel.shared.unregisterBrowserHook(id: id) }
        }

        func takeController(force: Bool = false) {
            guard scroll.window != nil, !scroll.isHiddenOrVeiled else { return }
            let model = PerformModel.shared
            let id = ObjectIdentifier(self)
            let hasSel = LightModel.shared.selectedID.map(ids.contains) == true
            let claim = force || hasSel || !model.hasVisibleBrowserSelection(excluding: id)
            let hook = PerformBrowserHook(
                id: id,
                isVisible: { [weak self] in
                    guard let self else { return false }
                    return self.scroll.window != nil && !self.scroll.isHiddenOrVeiled
                },
                rows: { [weak self] in self?.ids ?? [] },
                selection: { LightModel.shared.selectedID.map { [$0] } ?? [] },
                select: { [weak self] tid in
                    guard let self else { return }
                    LightModel.shared.selectedID = tid
                    if let r = self.ids.firstIndex(of: tid) {
                        self.applyingSelection = true
                        self.table.selectRowIndexes(IndexSet(integer: r), byExtendingSelection: false)
                        self.applyingSelection = false
                        self.center(r)
                    }
                    self.refreshVisible()
                },
                row: { [weak self] in
                    guard let self, let sid = LightModel.shared.selectedID else { return nil }
                    return self.ids.firstIndex(of: sid)
                },
                selectRow: { [weak self] r in
                    guard let self, self.ids.indices.contains(r) else { return }
                    LightModel.shared.selectedID = self.ids[r]
                    self.applyingSelection = true
                    self.table.selectRowIndexes(IndexSet(integer: r), byExtendingSelection: false)
                    self.applyingSelection = false
                    self.center(r)
                    self.refreshVisible()
                },
                back: { false }
            )
            hookRegistered = true
            model.registerBrowserHook(hook, claim: claim)
        }

        func releaseController() {
            guard hookRegistered else { return }
            hookRegistered = false
            PerformModel.shared.unregisterBrowserHook(id: ObjectIdentifier(self))
        }

        override init() {
            super.init()
            let t = table
            t.headerView = nil
            t.style = .plain
            t.rowHeight = 38
            t.intercellSpacing = .zero
            t.backgroundColor = .clear
            t.focusRingType = .none
            t.selectionHighlightStyle = .none
            t.allowsMultipleSelection = true
            t.allowsEmptySelection = true
            t.appearance = NSAppearance(named: .darkAqua)
            let col = NSTableColumn(identifier: .init("s"))
            col.resizingMask = .autoresizingMask
            t.addTableColumn(col)
            t.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
            t.dataSource = self
            t.delegate = self
            t.target = self
            t.doubleAction = #selector(doubleClick)
            t.onSelectRow = { [weak self] r in self?.selectClickedRow(r) }
            t.setDraggingSourceOperationMask(.copy, forLocal: true)
            t.setDraggingSourceOperationMask(.copy, forLocal: false)
            // [menus] the track menu, built when it opens (clickedRow is the row right-clicked)
            t.menu = SummitMenu.lazy { [weak self] in self?.menuItems() ?? [] }
            t.toolTip = L("light.row.help", en: "Click to see its show · double-click to load it on a free deck · right-click to generate")
            t.setAccessibilityLabel(L("light.shows", en: "Light shows"))
            scroll.documentView = t
            scroll.hasVerticalScroller = true
            scroll.autohidesScrollers = true
            scroll.scrollerStyle = .overlay
            scroll.drawsBackground = false
            scroll.appearance = NSAppearance(named: .darkAqua)
            t.hoverChanged = { [weak self] old, new in self?.hoverMoved(old, new) }
            scroll.uiAnchor("light.shows.list")
        }

        func update(rows newRows: [Track], version: Int) {
            let newIDs = newRows.map(\.id)
            if newIDs != ids {
                rows = newRows; ids = newIDs
                applyingSelection = true
                table.reloadData()
                restoreSelection()
                applyingSelection = false
            } else if version != lastVersion {
                rows = newRows
                let want = wantedSelectionIndexes()
                if want != table.selectedRowIndexes {
                    applyingSelection = true
                    table.selectRowIndexes(want, byExtendingSelection: false)
                    applyingSelection = false
                }
                refreshVisible()
            }
            lastVersion = version
            if !centered, let s = m.selectedID, let r = ids.firstIndex(of: s) {
                centered = true
                center(r)
            }
        }

        private func wantedSelectionIndexes() -> IndexSet {
            guard !m.selectedIDs.isEmpty else { return IndexSet() }
            return IndexSet(rows.indices.filter { m.selectedIDs.contains(rows[$0].id) })
        }

        private func restoreSelection() {
            table.selectRowIndexes(wantedSelectionIndexes(), byExtendingSelection: false)
        }

        private func isRowPicked(_ row: Int) -> Bool {
            table.selectedRowIndexes.contains(row)
        }

        /// Re-sets the visible rows' cells and backgrounds (a few dozen at most), no reload.
        func refreshVisible() {
            let t = table
            let vis = t.rows(in: t.visibleRect)
            guard vis.length > 0 else { return }
            for r in vis.location..<min(rows.count, vis.location + vis.length) {
                if let rv = t.rowView(atRow: r, makeIfNecessary: false) as? LightShowRowView {
                    let picked = isRowPicked(r)
                    rv.content.set(rows[r], selected: picked)
                    rv.isPicked = picked
                    rv.needsDisplay = true
                }
            }
        }

        func hoverMoved(_ old: Int, _ new: Int) {
            let t = table
            for r in [old, new] where r >= 0 && r < t.numberOfRows {
                if let rv = t.rowView(atRow: r, makeIfNecessary: false) as? LightShowRowView { rv.hover = r == new; rv.needsDisplay = true }
            }
        }

        func center(_ row: Int) {
            DispatchQueue.main.async { [weak self] in
                guard let t = self?.table as NSTableView?, let clip = t.enclosingScrollView?.contentView, row < t.numberOfRows else { return }
                let r = t.rect(ofRow: row)
                let y = max(0, min(r.midY - clip.bounds.height / 2, t.bounds.height - clip.bounds.height))
                clip.scroll(to: NSPoint(x: 0, y: y))
                t.enclosingScrollView?.reflectScrolledClipView(clip)
            }
        }

        func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

        /// [aklight] FastRow: no cell views; the row view draws the row's content in one pass (one layer per row).
        func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? { nil }

        private static let rowID = NSUserInterfaceItemIdentifier("light.show.row")
        func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
            // [r38] A row scrolled away is used again: a new view and layer for every row was most of a fast scroll's work.
            let v = tableView.makeView(withIdentifier: Self.rowID, owner: nil) as? LightShowRowView ?? LightShowRowView()
            v.identifier = Self.rowID
            let picked = isRowPicked(row)
            v.isPicked = picked
            v.hover = (tableView as? LightShowsTableView)?.hoverRow == row
            v.content.set(rows[row], selected: picked)
            return v
        }

        func selectClickedRow(_ r: Int) {
            guard rows.indices.contains(r) else { return }
            applyingSelection = true
            table.selectRowIndexes(IndexSet(integer: r), byExtendingSelection: false)
            applyingSelection = false
            m.setSelection(primary: rows[r].id, all: [rows[r].id])
            takeController(force: true)
            refreshVisible()
        }

        func tableViewSelectionDidChange(_ notification: Notification) {
            guard !applyingSelection, !table.didSelectOnMouseDown else { return }
            let picked = table.selectedRowIndexes.compactMap { rows.indices.contains($0) ? rows[$0].id : nil }
            let set = Set(picked)
            let primary: String?
            if picked.isEmpty {
                primary = nil
            } else if picked.count == 1 {
                primary = picked[0]
            } else if let cur = m.selectedID, set.contains(cur) {
                primary = cur
            } else {
                primary = picked[0]
            }
            m.setSelection(primary: primary, all: set)
            takeController(force: true)
            refreshVisible()
        }

        @objc func doubleClick() {
            let t = table
            guard rows.indices.contains(t.clickedRow) else { return }
            PerformModel.shared.loadToFreeDeck(rows[t.clickedRow].id, play: true)
        }

        func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
            guard rows.indices.contains(row) else { return nil }
            let sel = tableView.selectedRowIndexes.contains(row) ? tableView.selectedRowIndexes : IndexSet(integer: row)
            guard row == sel.first else { return nil }
            let ts = sel.compactMap { rows.indices.contains($0) ? rows[$0] : nil }
            return TrackDrag.pasteboardItem(ids: ts.map(\.id), titles: ts.map { "\($0.artist) – \($0.title)" }.joined(separator: "\n"))
        }

        // right-click: built when it opens, never observed while open
        func menuItems() -> [TrackMenuItem] {
            let t = table
            let clicked = t.menuRow >= 0 ? t.menuRow : t.clickedRow
            t.menuRow = -1
            guard let app else { return [] }
            let picked: [String]
            if rows.indices.contains(clicked) {
                if t.selectedRowIndexes.contains(clicked) {
                    picked = t.selectedRowIndexes.compactMap { rows.indices.contains($0) ? rows[$0].id : nil }
                } else {
                    picked = [rows[clicked].id]
                }
            } else {
                picked = t.selectedRowIndexes.compactMap { rows.indices.contains($0) ? rows[$0].id : nil }
            }
            guard !picked.isEmpty else { return [] }
            return app.trackMenu(picked)
        }
}

final class LightShowsTableView: NSTableView {
    private(set) var hoverRow = -1
    var hoverChanged: ((Int, Int) -> Void)?
    var onSelectRow: ((Int) -> Void)?
    var menuRow = -1
    private(set) var didSelectOnMouseDown = false
    private var area: NSTrackingArea?
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func cancelOperation(_ sender: Any?) { deselectAll(nil) }
    override func menu(for event: NSEvent) -> NSMenu? {
        menuRow = row(at: convert(event.locationInWindow, from: nil))
        return menu
    }
    override func mouseDown(with e: NSEvent) {
        if let w = window, w.firstResponder !== self { w.makeFirstResponder(self) }
        let r = row(at: convert(e.locationInWindow, from: nil))
        if r >= 0, e.modifierFlags.intersection([.shift, .command, .control, .option]).isEmpty, !selectedRowIndexes.contains(r) {
            didSelectOnMouseDown = true
            onSelectRow?(r)
        }
        defer { didSelectOnMouseDown = false }
        super.mouseDown(with: e)
    }
    // [aklight] No drawBackground override (it made AppKit CPU-paint every strip a scroll uncovers): backgroundColor
    // .clear draws the same nothing.
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let area { removeTrackingArea(area) }
        let a = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(a); area = a
    }
    override func mouseMoved(with e: NSEvent) { setHover(row(at: convert(e.locationInWindow, from: nil))) }
    override func mouseExited(with e: NSEvent) { setHover(-1) }
    override func scrollWheel(with e: NSEvent) {
        super.scrollWheel(with: e)
        if let w = window { setHover(row(at: convert(w.mouseLocationOutsideOfEventStream, from: nil))) }
    }
    private func setHover(_ r: Int) {
        guard r != hoverRow else { return }
        let old = hoverRow; hoverRow = r
        hoverChanged?(old, r)
    }
}

final class LightShowRowView: NSTableRowView {
    var isPicked = false
    var hover = false
    /// The row's content (what a `LightShowCell` showed), drawn by this row view: no cell view.
    let content = LightShowCell.Content()
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        setAccessibilityElement(true)
        setAccessibilityRole(.cell)
        content.owner = self
    }
    required init?(coder: NSCoder) { fatalError() }
    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        content.draw(in: bounds)
    }
    override func drawBackground(in dirtyRect: NSRect) {
        if isPicked { NSTokens.selection.setFill(); bounds.fill() }
        else if hover { NSColor(Tokens.tint(0.04)).setFill(); bounds.fill() }
    }
    override func drawSelection(in dirtyRect: NSRect) { drawBackground(in: dirtyRect) }
    override var isEmphasized: Bool { get { false } set {} }
}

/// One row's content, drawn by its row view (no cell view, no text fields, no subviews, no Auto Layout): setting a row
/// only marks it for display, never for layout. 38 pt tall, 12 pt sides, a 16 pt mark column; title / artist truncate
/// at the tail. [aklight] FastRow: text lines typeset once per (text, font, colour, width) in `RowTextCache`.
enum LightShowCell {
    static let titleFont = Typo.nsBody(12.5), titleBold = Typo.nsBody(12.5, weight: .semibold)
    static let small = Typo.nsBody(11), mono = Typo.nsMono(10), label = Typo.nsLabel(9)
    private static var symbols: [String: NSImage] = [:]
    @MainActor static func symbol(_ n: String, _ size: CGFloat, _ c: NSColor) -> NSImage? {
        let k = "\(n)|\(size)|\(c)"
        if let i = symbols[k] { return i }
        let cfg = NSImage.SymbolConfiguration(pointSize: size, weight: .regular).applying(.init(paletteColors: [c]))
        let i = NSImage(systemSymbolName: n, accessibilityDescription: nil)?.withSymbolConfiguration(cfg)
        symbols[k] = i
        return i
    }

    @MainActor final class Content {
        weak var owner: NSView?
        private var title = "", artist = "", deck = "", state = ""
        private var titleFont = LightShowCell.titleFont, titleColor = NSTokens.text
        private var deckColor = NSTokens.text, stateFont = LightShowCell.small, stateColor = NSTokens.faint
        private var mark: NSImage?
        private var dot = false
        private var progress: Double?

        func set(_ t: Track, selected: Bool) {
            let m = LightModel.shared
            let s = m.shows[t.id]
            let avail = m.ssAvailable.contains(t.id)
            let job = m.jobs[t.id]
            title = t.title; artist = t.artist
            titleFont = selected ? LightShowCell.titleBold : LightShowCell.titleFont
            titleColor = selected ? NSTokens.hi : NSTokens.text
            dot = false
            var tip: String?
            switch s {
            case .soundswitch: mark = LightShowCell.symbol("light.beacon.max.fill", 11, NSColor(Tokens.cyan)); tip = L("light.st.ss", en: "SoundSwitch script")
            case .generated, .other: mark = LightShowCell.symbol("light.beacon.max.fill", 11, NSColor(Tokens.violet)); tip = L("light.st.genHelp", en: "Generated by Summit")
            case nil:
                if avail { mark = LightShowCell.symbol("square.and.arrow.down", 10, NSTokens.faint); tip = L("light.st.avail", en: "Script in SoundSwitch") }
                else { mark = nil; dot = true }
            }
            if let d = PerformModel.shared.trackIDs.firstIndex(of: t.id) {
                deck = performDeckLetter(d); deckColor = NSColor(performDeckColor(d))
            } else { deck = "" }
            if let job {
                state = "\(Int((job.progress * 100).rounded()))%"; stateFont = LightShowCell.mono; stateColor = NSColor(Tokens.violet)
                tip = job.label; progress = job.progress
            } else if s == nil, let e = m.importErrors[t.id] {
                state = L("light.st.failed", en: "Import failed"); stateFont = LightShowCell.small; stateColor = NSColor(Tokens.danger)
                tip = e; progress = nil
            } else {
                state = LightNames.state(s, available: avail); stateFont = LightShowCell.small
                stateColor = s == nil ? NSTokens.faint : NSTokens.muted; progress = nil
            }
            let help = (job != nil || (s == nil && m.importErrors[t.id] != nil) ? tip : nil) ?? L("light.row.help", en: "Click to see its show · double-click to load it on a free deck · right-click to generate")
            if owner?.toolTip != help { owner?.toolTip = help }
            owner?.setAccessibilityLabel("\(t.title), \(t.artist)\(deck.isEmpty ? "" : ", deck \(deck)"), \(state)")
            owner?.needsDisplay = true
        }

        private static let tail: NSParagraphStyle = { let p = NSMutableParagraphStyle(); p.lineBreakMode = .byTruncatingTail; return p }()
        private func size(_ s: String, _ f: NSFont) -> CGSize { (s as NSString).size(withAttributes: [.font: f]) }
        private static func lineHeight(_ f: NSFont) -> CGFloat { ceil(f.ascender - f.descender + f.leading) }

        /// A cached line, its top at `top` in a flipped context (where NSString's line-fragment drawing put it).
        private func line(_ s: String, _ f: NSFont, _ c: NSColor, x: CGFloat, top: CGFloat, width: CGFloat?, _ ctx: CGContext) {
            let l = RowTextCache.shared.line(s, font: f, color: c.cgColor, width: width)
            ctx.saveGState()
            ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
            ctx.textPosition = CGPoint(x: x, y: top + f.ascender)
            CTLineDraw(l, ctx)
            ctx.restoreGState()
        }

        func draw(in b: CGRect) {
            guard let ctx = NSGraphicsContext.current?.cgContext else { return }
            let w = b.width, h = b.height
            let pad: CGFloat = 12, gap: CGFloat = 8
            if let mark {
                let s = mark.size
                mark.draw(in: CGRect(x: pad + (16 - s.width) / 2, y: (h - s.height) / 2, width: s.width, height: s.height))
            } else if dot {
                NSTokens.faint.setStroke()
                let p = NSBezierPath(ovalIn: CGRect(x: pad + 5.5, y: h / 2 - 2.5, width: 5, height: 5)); p.lineWidth = 1; p.stroke()
            }
            var right = w - pad
            let ss = size(state, stateFont)
            let sw = min(ceil(ss.width), max(0, w * 0.45))
            line(state, stateFont, stateColor, x: right - sw, top: (h - ss.height) / 2, width: sw, ctx)
            right -= sw + gap
            if !deck.isEmpty {
                let ds = size(deck, LightShowCell.label)
                line(deck, LightShowCell.label, deckColor, x: right - ceil(ds.width), top: (h - ds.height) / 2, width: nil, ctx)
                right -= ceil(ds.width) + gap
            }
            let x = pad + 16 + gap
            let th = Self.lineHeight(titleFont), ah = Self.lineHeight(LightShowCell.small)
            let top = (h - th - ah - 1) / 2
            let tw = max(0, right - x - 4)
            line(title, titleFont, titleColor, x: x, top: top, width: tw, ctx)
            line(artist, LightShowCell.small, NSTokens.muted, x: x, top: top + th + 1, width: tw, ctx)
            if let p = progress {
                NSColor(Tokens.violet).setFill(); CGRect(x: 0, y: h - 2, width: w * p, height: 2).fill()
            } else {
                NSTokens.lineSoft.setFill(); CGRect(x: 0, y: h - 1, width: w, height: 1).fill(using: .sourceOver)
            }
        }
    }
}
