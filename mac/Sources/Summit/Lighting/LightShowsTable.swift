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
    /// Something SwiftUI draws over the panel is open (the colour set editor): the detached table hides under it.
    var covered = false
    @Environment(AppModel.self) private var app

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> LDetachedPlaceholder {
        let t = LightShowsTableView()
        t.headerView = nil
        t.style = .plain
        t.rowHeight = 38
        t.intercellSpacing = .zero
        t.backgroundColor = .clear
        t.focusRingType = .none
        t.selectionHighlightStyle = .none
        t.allowsEmptySelection = true
        t.appearance = NSAppearance(named: .darkAqua)
        let col = NSTableColumn(identifier: .init("s"))
        col.resizingMask = .autoresizingMask
        t.addTableColumn(col)
        t.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        t.dataSource = context.coordinator
        t.delegate = context.coordinator
        t.target = context.coordinator
        t.action = #selector(Coordinator.click)
        t.doubleAction = #selector(Coordinator.doubleClick)
        t.setDraggingSourceOperationMask(.copy, forLocal: true)
        t.setDraggingSourceOperationMask(.copy, forLocal: false)
        // [menus] the track menu, built when it opens (clickedRow is the row right-clicked)
        t.menu = SummitMenu.lazy { [weak c = context.coordinator] in c?.menuItems() ?? [] }
        t.toolTip = L("light.row.help", en: "Click to see its show · double-click to load it on a free deck · right-click to generate")
        t.setAccessibilityLabel(L("light.shows", en: "Light shows"))
        let scroll = NSScrollView()
        scroll.documentView = t
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.drawsBackground = false
        scroll.appearance = NSAppearance(named: .darkAqua)
        t.hoverChanged = { [weak c = context.coordinator] old, new in c?.hoverMoved(old, new) }
        context.coordinator.table = t
        context.coordinator.update(self)
        scroll.uiAnchor("light.shows.list")
        return LDetachedPlaceholder(scroll)
    }

    func updateNSView(_ v: LDetachedPlaceholder, context: Context) {
        v.covered = covered
        context.coordinator.update(self)
    }

    /// SwiftUI never asks the table for its size.
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: LDetachedPlaceholder, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 300, height: proposal.height ?? 300)
    }

    @MainActor final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        var parent: LightShowsTable?
        weak var table: LightShowsTableView?
        var rows: [Track] = []
        var ids: [String] = []
        var lastVersion = -1
        var centered = false
        private var m: LightModel { LightModel.shared }

        func update(_ p: LightShowsTable) {
            parent = p
            guard let table else { return }
            let newIDs = p.rows.map(\.id)
            if newIDs != ids {
                rows = p.rows; ids = newIDs
                table.reloadData()
            } else if p.version != lastVersion {
                rows = p.rows
                refreshVisible()
            }
            lastVersion = p.version
            if !centered, let s = m.selectedID, let r = ids.firstIndex(of: s) {
                centered = true
                center(r)
            }
        }

        /// Re-sets the visible rows' cells and backgrounds (a few dozen at most), no reload.
        func refreshVisible() {
            guard let t = table else { return }
            let vis = t.rows(in: t.visibleRect)
            guard vis.length > 0 else { return }
            for r in vis.location..<min(rows.count, vis.location + vis.length) {
                if let cell = t.view(atColumn: 0, row: r, makeIfNecessary: false) as? LightShowCell { cell.set(rows[r], selected: rows[r].id == m.selectedID) }
                if let rv = t.rowView(atRow: r, makeIfNecessary: false) as? LightShowRowView {
                    rv.isPicked = rows[r].id == m.selectedID
                    rv.needsDisplay = true
                }
            }
        }

        func hoverMoved(_ old: Int, _ new: Int) {
            guard let t = table else { return }
            for r in [old, new] where r >= 0 && r < t.numberOfRows {
                if let rv = t.rowView(atRow: r, makeIfNecessary: false) as? LightShowRowView { rv.hover = r == new; rv.needsDisplay = true }
            }
        }

        func center(_ row: Int) {
            DispatchQueue.main.async { [weak self] in
                guard let t = self?.table, let clip = t.enclosingScrollView?.contentView, row < t.numberOfRows else { return }
                let r = t.rect(ofRow: row)
                let y = max(0, min(r.midY - clip.bounds.height / 2, t.bounds.height - clip.bounds.height))
                clip.scroll(to: NSPoint(x: 0, y: y))
                t.enclosingScrollView?.reflectScrolledClipView(clip)
            }
        }

        func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

        func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
            let id = NSUserInterfaceItemIdentifier("show")
            let v = (tableView.makeView(withIdentifier: id, owner: nil) as? LightShowCell) ?? LightShowCell(id)
            v.set(rows[row], selected: rows[row].id == m.selectedID)
            return v
        }

        func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
            let v = LightShowRowView()
            v.isPicked = rows[row].id == m.selectedID
            v.hover = (tableView as? LightShowsTableView)?.hoverRow == row
            return v
        }

        @objc func click() {
            guard let t = table, rows.indices.contains(t.clickedRow) else { return }
            m.selectedID = rows[t.clickedRow].id
        }

        @objc func doubleClick() {
            guard let t = table, rows.indices.contains(t.clickedRow) else { return }
            PerformModel.shared.loadToFreeDeck(rows[t.clickedRow].id, play: true)
        }

        func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
            guard rows.indices.contains(row) else { return nil }
            let t = rows[row]
            return TrackDrag.pasteboardItem(ids: [t.id], titles: "\(t.artist) – \(t.title)")
        }

        // right-click: built when it opens, never observed while open
        func menuItems() -> [TrackMenuItem] {
            guard let t = table, rows.indices.contains(t.clickedRow), let app = parent?.app else { return [] }
            return app.trackMenu([rows[t.clickedRow].id])
        }
    }
}

final class LightShowsTableView: NSTableView {
    private(set) var hoverRow = -1
    var hoverChanged: ((Int, Int) -> Void)?
    private var area: NSTrackingArea?
    override var acceptsFirstResponder: Bool { true }
    override func drawBackground(inClipRect clipRect: NSRect) {}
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
    override func drawBackground(in dirtyRect: NSRect) {
        if isPicked { NSTokens.selection.setFill(); bounds.fill() }
        else if hover { NSColor(Tokens.tint(0.04)).setFill(); bounds.fill() }
    }
    override func drawSelection(in dirtyRect: NSRect) { drawBackground(in: dirtyRect) }
    override var isEmphasized: Bool { get { false } set {} }
}

/// One row's content, drawn (no text fields, no subviews, no Auto Layout): setting a row only marks it for display,
/// never for layout, so scrolling never asks the SwiftUI window above for a layout pass. 38 pt tall, 12 pt sides, a
/// 16 pt mark column; title / artist truncate at the tail.
final class LightShowCell: NSView {
    private var title = "", artist = "", deck = "", state = ""
    private var titleFont = LightShowCell.titleFont, titleColor = NSTokens.text
    private var deckColor = NSTokens.text, stateFont = LightShowCell.small, stateColor = NSTokens.faint
    private var mark: NSImage?
    private var dot = false
    private var progress: Double?

    static let titleFont = Typo.nsBody(12.5), titleBold = Typo.nsBody(12.5, weight: .semibold)
    static let small = Typo.nsBody(11), mono = Typo.nsMono(10), label = Typo.nsLabel(9)
    private static var symbols: [String: NSImage] = [:]
    static func symbol(_ n: String, _ size: CGFloat, _ c: NSColor) -> NSImage? {
        let k = "\(n)|\(size)|\(c)"
        if let i = symbols[k] { return i }
        let cfg = NSImage.SymbolConfiguration(pointSize: size, weight: .regular).applying(.init(paletteColors: [c]))
        let i = NSImage(systemSymbolName: n, accessibilityDescription: nil)?.withSymbolConfiguration(cfg)
        symbols[k] = i
        return i
    }

    init(_ id: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        identifier = id
        setAccessibilityElement(true)
        setAccessibilityRole(.cell)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override var isOpaque: Bool { false }

    @MainActor func set(_ t: Track, selected: Bool) {
        let m = LightModel.shared
        let s = m.shows[t.id]
        let avail = m.ssAvailable.contains(t.id)
        let job = m.jobs[t.id]
        title = t.title; artist = t.artist
        titleFont = selected ? Self.titleBold : Self.titleFont
        titleColor = selected ? NSTokens.hi : NSTokens.text
        dot = false
        var tip: String?
        switch s {
        case .soundswitch: mark = Self.symbol("light.beacon.max.fill", 11, NSColor(Tokens.cyan)); tip = L("light.st.ss", en: "SoundSwitch script")
        case .generated, .other: mark = Self.symbol("light.beacon.max.fill", 11, NSColor(Tokens.violet)); tip = L("light.st.genHelp", en: "Generated by Summit")
        case nil:
            if avail { mark = Self.symbol("square.and.arrow.down", 10, NSTokens.faint); tip = L("light.st.avail", en: "Script in SoundSwitch") }
            else { mark = nil; dot = true }
        }
        if let d = PerformModel.shared.trackIDs.firstIndex(of: t.id) {
            deck = performDeckLetter(d); deckColor = NSColor(performDeckColor(d))
        } else { deck = "" }
        if let job {
            state = "\(Int((job.progress * 100).rounded()))%"; stateFont = Self.mono; stateColor = NSColor(Tokens.violet)
            tip = job.label; progress = job.progress
        } else if s == nil, let e = m.importErrors[t.id] {
            state = L("light.st.failed", en: "Import failed"); stateFont = Self.small; stateColor = NSColor(Tokens.danger)
            tip = e; progress = nil
        } else {
            state = LightNames.state(s, available: avail); stateFont = Self.small
            stateColor = s == nil ? NSTokens.faint : NSTokens.muted; progress = nil
        }
        toolTip = (job != nil || (s == nil && m.importErrors[t.id] != nil) ? tip : nil) ?? L("light.row.help", en: "Click to see its show · double-click to load it on a free deck · right-click to generate")
        setAccessibilityLabel("\(t.title), \(t.artist)\(deck.isEmpty ? "" : ", deck \(deck)"), \(state)")
        needsDisplay = true
    }

    private static let tail: NSParagraphStyle = { let p = NSMutableParagraphStyle(); p.lineBreakMode = .byTruncatingTail; return p }()

    private func size(_ s: String, _ f: NSFont) -> CGSize { (s as NSString).size(withAttributes: [.font: f]) }

    override func draw(_ dirtyRect: NSRect) {
        let w = bounds.width, h = bounds.height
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
        (state as NSString).draw(with: CGRect(x: right - sw, y: (h - ss.height) / 2, width: sw, height: ss.height), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine],
                                 attributes: [.font: stateFont, .foregroundColor: stateColor, .paragraphStyle: Self.tail])
        right -= sw + gap
        if !deck.isEmpty {
            let ds = size(deck, Self.label)
            (deck as NSString).draw(at: CGPoint(x: right - ceil(ds.width), y: (h - ds.height) / 2), withAttributes: [.font: Self.label, .foregroundColor: deckColor])
            right -= ceil(ds.width) + gap
        }
        let x = pad + 16 + gap
        let th = ceil(titleFont.ascender - titleFont.descender + titleFont.leading), ah = ceil(Self.small.ascender - Self.small.descender + Self.small.leading)
        let top = (h - th - ah - 1) / 2
        let tw = max(0, right - x - 4)
        (title as NSString).draw(with: CGRect(x: x, y: top, width: tw, height: th), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine],
                                 attributes: [.font: titleFont, .foregroundColor: titleColor, .paragraphStyle: Self.tail])
        (artist as NSString).draw(with: CGRect(x: x, y: top + th + 1, width: tw, height: ah), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine],
                                  attributes: [.font: Self.small, .foregroundColor: NSTokens.muted, .paragraphStyle: Self.tail])
        if let p = progress {
            NSColor(Tokens.violet).setFill(); CGRect(x: 0, y: h - 2, width: w * p, height: 2).fill()
        } else {
            NSTokens.lineSoft.setFill(); CGRect(x: 0, y: h - 1, width: w, height: 1).fill(using: .sourceOver)
        }
    }
}

/// [aklight] Keeps an AppKit subtree that changes layout at frame rate (a table tiling rows while it scrolls) out of
/// SwiftUI's view hierarchy: SwiftUI places this empty placeholder; the content lives in the shell's AppKit container
/// (KeptScreensHost.Container, above the screen's hosting view) at the placeholder's frame, shown while it is.
/// Inside the hosting view every scroll step's tiling became a whole-window SwiftUI transaction (28–57 late frames
/// scrolling the shows list at speed); outside it the same list scrolls with 0. Without a container (a view hosted on
/// its own in a test) the content is embedded in the placeholder as usual.
final class LDetachedPlaceholder: NSView {
    let content: NSView
    var covered = false { didSet { if covered != oldValue { sync() } } }
    private weak var container: NSView?
    private var tokens: [NSObjectProtocol] = []
    private var kvo: [NSKeyValueObservation] = []

    init(_ content: NSView) {
        self.content = content
        super.init(frame: .zero)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func hitTest(_ point: NSPoint) -> NSView? { container == nil ? super.hitTest(point) : nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        attach()
    }
    override func removeFromSuperview() { detach(); content.removeFromSuperview(); super.removeFromSuperview() }

    private func detach() {
        tokens.forEach(NotificationCenter.default.removeObserver); tokens = []
        kvo = []
    }

    private func attach() {
        detach()
        guard window != nil else { content.removeFromSuperview(); container = nil; return }
        var c: NSView? = superview
        while let x = c, !(x is KeptScreensHost.Container), !(x is LDetachHost) { c = x.superview }
        if let h = c as? LDetachHost { c = h.detachedView }   // [aklight] an AppKit screen: its layer for detached content
        container = c
        guard let c else {
            if content.superview !== self { content.frame = bounds; content.autoresizingMask = [.width, .height]; addSubview(content) }
            return
        }
        content.autoresizingMask = []
        if content.superview !== c { c.addSubview(content, positioned: .above, relativeTo: nil) }
        var v: NSView? = self
        while let x = v, x !== c, x !== c.superview {
            x.postsFrameChangedNotifications = true
            tokens.append(NotificationCenter.default.addObserver(forName: NSView.frameDidChangeNotification, object: x, queue: nil) { [weak self] _ in
                MainActor.assumeIsolated { self?.sync() }
            })
            kvo.append(x.observe(\.isHidden) { [weak self] _, _ in MainActor.assumeIsolated { self?.sync() } })
            v = x.superview
        }
        sync()
    }

    private func sync() {
        guard let c = container, content.superview === c else { return }
        let f = convert(bounds, to: c)
        if content.frame != f { content.frame = f }
        let hide = covered || window == nil || isHiddenOrHasHiddenAncestor
        if content.isHidden != hide { content.isHidden = hide }
    }
    override func setFrameSize(_ s: NSSize) { super.setFrameSize(s); sync() }
    override func setFrameOrigin(_ p: NSPoint) { super.setFrameOrigin(p); sync() }
}
