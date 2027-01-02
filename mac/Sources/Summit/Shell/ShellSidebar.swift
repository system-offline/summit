import AppKit
import SummitCoreKit
import SummitKit
import SummitUI

/// [akshell] The sidebar in AppKit: a source-list NSOutlineView (Workspaces / Explore sections, counts), the brand
/// above it, and a pinned Hardware & Devices footer + Settings + DB status at the foot. Frames only. A route change
/// repaints two rows; counts update their labels; a width change (divider drag) re-frames the views, nothing else.
/// Rows are drag sources (drag one out of the window → that screen in its own window) and track drop targets (Playlists
/// takes tracks; Playlists / Perform / Mix Tree spring-load).
@MainActor final class ShellSidebar: NSView, NSOutlineViewDataSource, NSOutlineViewDelegate {
    enum Item { case section(Int), screen(Screen) }
    /// Reference wrappers (an outline view keys items by identity).
    final class Node { let item: Item; let children: [Node]; init(_ i: Item, _ c: [Node] = []) { item = i; children = c } }

    private let model: AppModel
    private let state: ShellState
    private let scroll = NSScrollView()
    private let outline = ShellSidebarOutline()
    private let brandIcon = NSImageView()
    private let brandText = NSTextField(labelWithString: "")
    private let hwLine = NSView()
    private let hwHeader = ShellSectionHeader(title: L("nav.hardwareDevices", en: "Hardware & Devices"))
    private let controllersRow: ShellNavRow
    private let syncRow: ShellNavRow
    private let footLine = NSView()
    private let settingsRow: ShellNavRow
    private let badge = ShellConnectionBadge()
    /// Hides this sidebar; the top bar's button brings it back.
    private let hide = ShellIconButton(symbol: "chevron.left.2", size: 12)
    private var nodes: [Node] = []
    private var rows: [Screen: ShellNavRow] = [:]
    private var headers: [Int: ShellSectionHeader] = [:]
    private var loops: [ShellObservation] = []
    private var compact = false
    private var syncShown = false

    override var isFlipped: Bool { true }

    init(model: AppModel, state: ShellState) {
        self.model = model
        self.state = state
        controllersRow = ShellNavRow(screen: .controllers, model: model)
        syncRow = ShellNavRow(screen: .sync, model: model)
        settingsRow = ShellNavRow(screen: .settings, model: model)
        super.init(frame: NSRect(x: 0, y: 0, width: Tokens.sidebarWidth, height: 800))
        wantsLayer = true
        layer?.backgroundColor = NSTokens.panel.cgColor

        brandIcon.image = Self.brandMark
        brandIcon.contentTintColor = nil
        brandIcon.imageScaling = .scaleNone
        brandIcon.shadow = nil
        brandText.attributedStringValue = NSAttributedString(string: "SUMMIT", attributes: [
            .font: NSFont(name: "Michroma", size: 13) ?? .systemFont(ofSize: 13), .kern: 2.4, .foregroundColor: NSTokens.hi])
        brandText.shadow = nil
        hwLine.wantsLayer = true
        hwLine.layer?.backgroundColor = NSTokens.line.cgColor
        footLine.wantsLayer = true
        footLine.layer?.backgroundColor = NSTokens.line.cgColor

        outline.headerView = nil
        outline.style = .plain
        outline.backgroundColor = .clear
        outline.selectionHighlightStyle = .none
        outline.intercellSpacing = NSSize(width: 0, height: 1)
        outline.indentationPerLevel = 0
        outline.indentationMarkerFollowsCell = false
        outline.focusRingType = .none
        outline.usesAutomaticRowHeights = false
        outline.floatsGroupRows = false
        outline.allowsEmptySelection = true
        let col = NSTableColumn(identifier: .init("nav"))
        col.resizingMask = .autoresizingMask
        outline.addTableColumn(col)
        outline.outlineTableColumn = col
        outline.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        outline.dataSource = self
        outline.delegate = self
        outline.registerForDraggedTypes([TrackDrag.pasteboardType])
        outline.draggingDestinationFeedbackStyle = .none
        outline.sidebar = self
        scroll.documentView = outline
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = false
        scroll.hasHorizontalScroller = false
        scroll.verticalScrollElasticity = .allowed
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentInsets = NSEdgeInsets(top: 0, left: 0, bottom: Tokens.s4, right: 0)

        controllersRow.onClick = { [weak model] in model?.router.go(.controllers) }
        controllersRow.menu = SummitMenu.lazy { [weak self] in self?.menuItems(.controllers) ?? [] }
        syncRow.onClick = { [weak model] in model?.router.go(.sync) }
        syncRow.menu = SummitMenu.lazy { [weak self] in self?.menuItems(.sync) ?? [] }
        settingsRow.onClick = { [weak model] in model?.router.go(.settings) }
        settingsRow.menu = SummitMenu.lazy { [weak self] in self?.menuItems(.settings) ?? [] }
        rows[.controllers] = controllersRow
        rows[.sync] = syncRow
        [scroll, brandIcon, brandText, hwLine, hwHeader, controllersRow, syncRow, footLine, settingsRow, hide, badge].forEach(addSubview)
        hide.title = L("shell.hideSidebarWord", en: "Hide sidebar")
        hide.help = L("shell.hideSidebar", en: "Hide the sidebar (⌃⌘S)")
        hide.action = { ShellPrefs.toggleCollapsed() }
        hide.uiAnchor("sidebar.hide")
        syncShown = model.syncAvailable
        syncRow.isHidden = !syncShown
        rebuild()

        let r = model.router
        loops.append(ShellObservation(read: { _ = r.screen; _ = state.compact; _ = state.trafficLights }, apply: { [weak self] in self?.routeOrMode() }))
        loops.append(ShellObservation(read: { [model] in
            _ = model.playlists.state.isLoaded; _ = model.playlists.playlists.count
            _ = model.library.state.isLoaded; _ = model.library.liked.count; _ = model.library.tracks.count
        }, apply: { [weak self] in self?.counts() }))
        loops.append(ShellObservation(read: { [model] in _ = model.syncAvailable; _ = model.syncDevices }, apply: { [weak self] in self?.sync() }))
        loops.append(ShellObservation(read: { [model] in _ = model.core.phase }, apply: { [weak self] in self?.badge.update(self?.model.core) }))
        loops.append(ShellObservation(read: { _ = ShellWindows.shared?.entries.count }, apply: { [weak self] in self?.detachedChanged() }))
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Jog-Dial Summit vector mark: graphite platter track, Cobalt/Amethyst GMT bezel arcs, 12-o'clock cue tick,
    /// and razor-sharp mitered twin-peak monogram matching `mac/Resources/icon.png`.
    private static let brandMark: NSImage = {
        let size = NSSize(width: 18, height: 18)
        let img = NSImage(size: size, flipped: false) { _ in
            let c = NSPoint(x: 9, y: 9)
            let rOuter: CGFloat = 7.65

            let track = NSBezierPath()
            track.appendArc(withCenter: c, radius: rOuter, startAngle: 0, endAngle: 360)
            track.lineWidth = 1.35
            NSColor(white: 1, alpha: 0.16).setStroke()
            track.stroke()

            let cobaltArc = NSBezierPath()
            cobaltArc.appendArc(withCenter: c, radius: rOuter, startAngle: -52, endAngle: 78, clockwise: false)
            cobaltArc.lineWidth = 1.45
            cobaltArc.lineCapStyle = .butt
            NSTokens.cobaltText.setStroke()
            cobaltArc.stroke()

            let amethystArc = NSBezierPath()
            amethystArc.appendArc(withCenter: c, radius: rOuter, startAngle: 138, endAngle: 242, clockwise: false)
            amethystArc.lineWidth = 1.45
            amethystArc.lineCapStyle = .butt
            NSTokens.amethystText.setStroke()
            amethystArc.stroke()

            NSTokens.hi.setFill()
            NSRect(x: 8.4, y: 14.0, width: 1.2, height: 1.9).fill()

            let slopeFill = NSBezierPath()
            slopeFill.move(to: NSPoint(x: 10.55, y: 11.75))
            slopeFill.line(to: NSPoint(x: 9.25, y: 7.05))
            slopeFill.line(to: NSPoint(x: 13.0, y: 7.05))
            slopeFill.close()
            NSTokens.cobaltFill.withAlphaComponent(0.35).setFill()
            slopeFill.fill()

            let peaks = NSBezierPath()
            peaks.move(to: NSPoint(x: 5.0, y: 7.05))
            peaks.line(to: NSPoint(x: 7.45, y: 10.55))
            peaks.line(to: NSPoint(x: 8.9, y: 8.85))
            peaks.line(to: NSPoint(x: 10.55, y: 11.75))
            peaks.line(to: NSPoint(x: 13.0, y: 7.05))
            peaks.lineWidth = 1.35
            peaks.lineJoinStyle = .miter
            peaks.miterLimit = 6
            peaks.lineCapStyle = .butt
            NSTokens.hi.setStroke()
            peaks.stroke()
            return true
        }
        img.isTemplate = false
        return img
    }()

    // MARK: model

    private func rebuild() {
        func sec(_ i: Int, _ s: [Screen]) -> Node { Node(.section(i), s.map { Node(.screen($0)) }) }
        nodes = [sec(0, [.library, .perform, .lighting]),
                 sec(1, [.playlists, .search, .map, .discover, .tree])]
        outline.reloadData()
        outline.expandItem(nil, expandChildren: true)
    }

    private func row(_ s: Screen) -> ShellNavRow {
        if let r = rows[s] { return r }
        let r = ShellNavRow(screen: s, model: model)
        r.onClick = { [weak model] in model?.router.go(s) }
        r.menu = SummitMenu.lazy { [weak self] in self?.menuItems(s) ?? [] }
        rows[s] = r
        return r
    }

    private func routeOrMode() {
        let cur = KeepAlive.slot(model.router.screen)
        if compact != state.compact {
            compact = state.compact
            for r in rows.values { r.compact = compact }
            settingsRow.compact = compact
            hwHeader.compact = compact
            hwHeader.isHidden = compact
            badge.compact = compact
            brandText.isHidden = compact
            hide.title = compact ? nil : L("shell.hideSidebarWord", en: "Hide sidebar")
            for h in headers.values { h.compact = compact }
            outline.noteHeightOfRows(withIndexesChanged: IndexSet(integersIn: 0..<outline.numberOfRows))
        }
        let r = model.router
        for (s, row) in rows { row.on = r.flag(s).on }
        settingsRow.on = r.flag(.settings).on
        _ = cur
        needsLayout = true
    }

    private func counts() {
        let p = model.playlists, l = model.library
        row(.playlists).count = p.state.isLoaded ? p.playlists.count : nil
        row(.library).count = l.state.isLoaded ? l.tracks.count : nil
    }

    private func sync() {
        if model.syncAvailable != syncShown {
            syncShown = model.syncAvailable
            syncRow.isHidden = !syncShown
            needsLayout = true
        }
        let on = model.syncDevices.filter(\.connected)
        syncRow.led = on.isEmpty ? nil : ShellNavRow.LED(busy: on.contains { $0.busy == true }, help: on.map(\.name).joined(separator: ", "))
    }

    private func detachedChanged() {
        for (s, r) in rows { r.detached = ShellWindows.shared?.entry(slot: s) != nil && s != .liked }
        settingsRow.detached = ShellWindows.shared?.entry(slot: .settings) != nil
    }

    func menuItems(_ screen: Screen?) -> [TrackMenuItem] {
        guard let screen else { return [] }
        if let e = ShellWindows.shared?.entry(slot: screen) {
            return [.action(L("shell.win.show", en: "Show window")) { ShellWindows.shared?.focus(e) },
                    .action(L("shell.win.back", en: "Back to main window")) { ShellWindows.shared?.returnToMain(e) }]
        }
        return [.action(L("shell.win.open", en: "Open in New Window")) { ShellWindows.shared?.open(.screen(screen)) }]
    }

    // MARK: layout

    override func layout() {
        super.layout()
        // [akshell] Only frames that change: a set, even to the same rect, reached NSTableView's focus-ring and
        // tracking-area checks on every switch.
        func put(_ v: NSView, _ r: CGRect) { if v.frame != r { v.frame = r } }
        let w = bounds.width, h = bounds.height
        let top: CGFloat = state.trafficLights ? 40 : Tokens.s4
        // Brand row (13 pt type, ~18 pt line).
        let brandH: CGFloat = 18
        if compact {
            put(brandIcon, CGRect(x: 0, y: top, width: w, height: brandH))
        } else {
            let iw = ceil(brandIcon.image?.size.width ?? 16)
            put(brandIcon, CGRect(x: Tokens.s4, y: top, width: iw, height: brandH))
            let tw = ceil(brandText.attributedStringValue.size().width) + 4
            let tx = Tokens.s4 + iw + 8 - 2
            put(brandText, CGRect(x: tx, y: top + (brandH - 17) / 2, width: min(tw, max(0, w - tx)), height: 17))
        }
        let listTop = top + brandH + (compact ? Tokens.s2 : Tokens.s4) + 0.5
        // Foot: Hardware & Devices (Controllers, optional Sync), hairline, Settings (⌘,), Hide, DB badge.
        let badgeH: CGFloat = 14
        let badgeY = h - Tokens.s2 - badgeH
        put(badge, CGRect(x: compact ? 0 : Tokens.s4, y: badgeY, width: compact ? w : w - Tokens.s4 * 2, height: badgeH))
        let hs = hide.side, hideY = badgeY - Tokens.s2 - hs.height
        put(hide, CGRect(x: compact ? ((w - hs.width) / 2).rounded() : Tokens.s4 - 8, y: hideY, width: hs.width, height: hs.height))
        let settingsY = hideY - Tokens.s1 - 30
        put(settingsRow, CGRect(x: 0, y: settingsY, width: w, height: 30))
        let px = 1 / (window?.backingScaleFactor ?? 2)
        let footLineY = settingsY - Tokens.s1 - px
        put(footLine, CGRect(x: 0, y: footLineY, width: w, height: px))
        var hwTop = footLineY - Tokens.s1
        if syncShown {
            hwTop -= 30
            put(syncRow, CGRect(x: 0, y: hwTop, width: w, height: 30))
            hwTop -= 1
        }
        hwTop -= 30
        put(controllersRow, CGRect(x: 0, y: hwTop, width: w, height: 30))
        if !compact {
            let hdrH = ShellSectionHeader.height
            hwTop -= hdrH
            put(hwHeader, CGRect(x: 0, y: hwTop, width: w, height: hdrH))
        } else {
            hwTop -= Tokens.s1
        }
        let hwLineY = hwTop - px
        put(hwLine, CGRect(x: 0, y: hwLineY, width: w, height: px))
        let sf = CGRect(x: 0, y: listTop, width: w, height: max(0, hwLineY - listTop))
        put(scroll, sf)
        if let c = outline.tableColumns.first, c.width != w { c.width = w }
    }

    // MARK: data source / delegate

    func outlineView(_ o: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
        guard let n = item as? Node else { return nodes.count }
        return n.children.count
    }
    func outlineView(_ o: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
        guard let n = item as? Node else { return nodes[index] }
        return n.children[index]
    }
    func outlineView(_ o: NSOutlineView, isItemExpandable item: Any) -> Bool { !((item as? Node)?.children.isEmpty ?? true) }
    func outlineView(_ o: NSOutlineView, shouldShowOutlineCellForItem item: Any) -> Bool { false }
    func outlineView(_ o: NSOutlineView, shouldCollapseItem item: Any) -> Bool { false }
    func outlineView(_ o: NSOutlineView, shouldSelectItem item: Any) -> Bool { false }
    func outlineView(_ o: NSOutlineView, isGroupItem item: Any) -> Bool { false }
    func outlineView(_ o: NSOutlineView, heightOfRowByItem item: Any) -> CGFloat {
        guard let n = item as? Node else { return 30 }
        switch n.item {
        case .screen: return 30
        case .section: return compact ? 8 : ShellSectionHeader.height
        }
    }
    func outlineView(_ o: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any) -> NSView? {
        guard let n = item as? Node else { return nil }
        switch n.item {
        case .screen(let s): return row(s)
        case .section(let i):
            if let h = headers[i] { return h }
            let h = ShellSectionHeader(title: [L("nav.workspaces", en: "Workspaces"), L("nav.explore")][i])
            h.compact = compact
            headers[i] = h
            return h
        }
    }
    func outlineView(_ o: NSOutlineView, rowViewForItem item: Any) -> NSTableRowView? { ShellPlainRowView() }

    // Tracks dropped on a row: Playlists asks where; Playlists / Perform / Mix Tree spring-load.
    private var target: Screen? { didSet { if target != oldValue { targetChanged(oldValue) } } }
    private var spring: Timer?
    func outlineView(_ o: NSOutlineView, validateDrop info: NSDraggingInfo, proposedItem item: Any?, proposedChildIndex index: Int) -> NSDragOperation {
        // The row under the pointer, whatever the outline view proposes (it offers "between rows" too).
        let row = o.row(at: o.convert(info.draggingLocation, from: nil))
        guard info.draggingPasteboard.types?.contains(TrackDrag.pasteboardType) == true, row >= 0,
              let n = o.item(atRow: row) as? Node, case .screen(let s) = n.item, [.playlists, .perform, .tree].contains(s) else {
            target = nil; return []
        }
        o.setDropItem(n, dropChildIndex: NSOutlineViewDropOnItemIndex)
        target = s
        return s == .playlists ? .copy : []
    }
    func outlineView(_ o: NSOutlineView, acceptDrop info: NSDraggingInfo, item: Any?, childIndex index: Int) -> Bool {
        let s = target
        target = nil
        let ids = TrackDrag.ids(from: info.draggingPasteboard)
        guard !ids.isEmpty, let s else { return false }
        if s == .playlists {
            guard let w = model.window else { return false }
            AppModel.presentMenu(model.dropOnPlaylistsMenu(ids), w.mouseLocationOutsideOfEventStream, w)
            return true
        }
        guard s == .liked else { return false }
        let new = ids.filter { !model.library.isLiked($0) }
        for id in new { model.library.setLiked(id, true) }
        if !new.isEmpty { model.toasts.show(Strings.libLikedN(new.count), undoing: model.undoManager) }
        return true
    }
    func dragExited() { target = nil }
    private func targetChanged(_ old: Screen?) {
        if let old { rows[old]?.targeted = false }
        spring?.invalidate(); spring = nil
        guard let t = target else { return }
        rows[t]?.targeted = true
        guard t != .liked else { return }
        spring = ShellRunLoop.after(0.55) { [weak self] in
            guard let self, self.target == t, self.model.router.screen != t else { return }
            self.model.router.go(t)
        }
    }
}

/// The outline view: knows the screen under a right-click, tells the sidebar when a drag leaves.
final class ShellSidebarOutline: NSOutlineView {
    weak var sidebar: ShellSidebar?
    var clickedScreen: Screen? {
        guard clickedRow >= 0, let n = item(atRow: clickedRow) as? ShellSidebar.Node, case .screen(let s) = n.item else { return nil }
        return s
    }
    override func draggingExited(_ sender: NSDraggingInfo?) { super.draggingExited(sender); sidebar?.dragExited() }
    override func draggingEnded(_ sender: NSDraggingInfo) { sidebar?.dragExited() }   // (no super: NSOutlineView has no such method, calling it raised)
    override func validateProposedFirstResponder(_ r: NSResponder, for e: NSEvent?) -> Bool { true }
    override var acceptsFirstResponder: Bool { false }
    override func frameOfOutlineCell(atRow row: Int) -> NSRect { .zero }
    override func frameOfCell(atColumn column: Int, row: Int) -> NSRect {   // no indentation: rows span the width
        let r = super.frameOfCell(atColumn: column, row: row)
        return NSRect(x: 0, y: r.minY, width: bounds.width, height: r.height)
    }
}

/// A row view that draws nothing (the nav row draws its own highlight).
final class ShellPlainRowView: NSTableRowView {
    override func drawBackground(in r: NSRect) {}
    override func drawSelection(in r: NSRect) {}
    override var isEmphasized: Bool { get { false } set {} }
}

/// "EXPLORE" / "LIBRARY" / "DEVICES" (labelStyle 9.5, faint, tracking 2); a hairline in the compact rail.
@MainActor final class ShellSectionHeader: NSView {
    static let height: CGFloat = 12 + 12 + 4
    private let label = NSTextField(labelWithString: "")
    private let line = NSView()
    var compact = false { didSet { label.isHidden = compact; line.isHidden = !compact; needsLayout = true } }
    override var isFlipped: Bool { true }
    init(title: String) {
        super.init(frame: .zero)
        label.attributedStringValue = NSAttributedString(string: title.uppercased(), attributes: [
            .font: ShellFont.exo(9.5), .kern: 2, .foregroundColor: NSTokens.faint])
        label.lineBreakMode = .byTruncatingTail
        line.wantsLayer = true
        line.layer?.backgroundColor = NSTokens.line.cgColor
        line.isHidden = true
        addSubview(label); addSubview(line)
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func layout() {
        super.layout()
        label.frame = CGRect(x: Tokens.s4 - 2, y: Tokens.s3 + 0.5, width: max(0, bounds.width - Tokens.s4 * 2 + 4), height: 12)
        let px = 1 / (window?.backingScaleFactor ?? 2)
        line.frame = CGRect(x: 14, y: ((bounds.height - px) / 2).rounded(.down), width: max(0, bounds.width - 28), height: px)
    }
}

/// One nav row (SwiftUI NavItem): icon, title (upper case, Exo 2), LED, count, "in its own window" mark; the current
/// screen tinted with the sign-blue edge; hover; a drop-target outline.
@MainActor final class ShellNavRow: NSView {
    struct LED: Equatable { var busy: Bool; var help: String }
    let screen: Screen
    var onClick: () -> Void = {}
    var on = false { didSet { if on != oldValue { restyle() } } }
    var compact = false { didSet { if compact != oldValue { restyle(); needsLayout = true } } }
    var count: Int? { didSet { if count != oldValue { countLabel.stringValue = count.map { ShellFont.grouped.string(from: NSNumber(value: $0)) ?? String($0) } ?? ""; countLabel.isHidden = count == nil; needsLayout = true } } }
    var led: LED? { didSet { if led != oldValue { ledChanged() } } }
    var detached = false { didSet { if detached != oldValue { win.isHidden = !detached; needsLayout = true } } }
    var targeted = false { didSet { if targeted != oldValue { restyle() } } }
    private var hover = false { didSet { if hover != oldValue { restyle() } } }
    private let icon = NSImageView()
    private let title = NSTextField(labelWithString: "")
    private let countLabel = NSTextField(labelWithString: "")
    private let ledDot = CALayer()
    private let win = NSImageView()
    private let edge = CALayer()
    private var tracking: NSTrackingArea?
    private var titleW: CGFloat = 0

    override var isFlipped: Bool { true }

    init(screen: Screen, model: AppModel) {
        self.screen = screen
        super.init(frame: NSRect(x: 0, y: 0, width: 200, height: 30))
        wantsLayer = true
        icon.imageScaling = .scaleNone
        let t = NSAttributedString(string: screen.title.uppercased(), attributes: [.font: ShellFont.exo(11.5), .kern: 1.2])
        titleW = ceil(t.size().width) + 4
        title.attributedStringValue = t
        title.lineBreakMode = .byTruncatingTail
        title.cell?.truncatesLastVisibleLine = true
        countLabel.font = Typo.nsMono(10)
        countLabel.isHidden = true
        countLabel.alignment = .right
        win.image = NSImage(systemSymbolName: "macwindow", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 9.5, weight: .regular))
        win.contentTintColor = NSTokens.faint
        win.toolTip = L("shell.win.inOwn", en: "Open in its own window")
        win.isHidden = true
        win.uiAnchor("nav.win.\(screen.rawValue)")
        ledDot.cornerRadius = 3
        ledDot.isHidden = true
        ledDot.shadowOpacity = 1
        ledDot.shadowRadius = 3
        ledDot.shadowOffset = .zero
        edge.backgroundColor = NSTokens.sign.cgColor
        edge.shadowColor = NSTokens.sign.cgColor
        edge.shadowOpacity = 1
        edge.shadowRadius = 4
        edge.shadowOffset = .zero
        edge.isHidden = true
        [icon, title, countLabel, win].forEach(addSubview)
        layer?.addSublayer(ledDot)
        layer?.addSublayer(edge)
        toolTip = baseTip
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(screen.title)
        uiAnchor("nav.\(screen.rawValue)")
        restyle()
    }
    required init?(coder: NSCoder) { fatalError() }

    /// "Library  (⌘6)": the screen and its key.
    private var baseTip: String {
        let key = screen == .settings ? "⌘," : Screen.sidebarOrder.firstIndex(of: screen).flatMap { $0 < 9 ? "⌘\($0 + 1)" : nil }
        return key.map { "\(screen.title)  (\($0))" } ?? screen.title
    }

    private static var symbols: [String: NSImage] = [:]
    private static func symbol(_ name: String, _ size: CGFloat) -> NSImage? {
        let k = "\(name)|\(size)"
        if let i = symbols[k] { return i }
        let i = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: size, weight: .medium))
        symbols[k] = i
        return i
    }

    private func restyle() {
        let c = on ? NSTokens.hi : hover ? NSTokens.text : NSTokens.muted
        let img = Self.symbol(screen.symbol, compact ? 14 : 12)   // [akshell] cached: a restyle per switch made it anew
        if icon.image !== img { icon.image = img }
        icon.contentTintColor = on ? NSTokens.cobaltText : c
        title.textColor = c
        countLabel.textColor = on ? NSTokens.cobaltText : NSTokens.faint
        layer?.backgroundColor = on ? NSTokens.cobaltWash.cgColor : hover ? NSColor(Tokens.tint(0.04)).cgColor : nil
        layer?.borderWidth = targeted ? 1 : 0
        layer?.borderColor = NSTokens.cobaltText.cgColor
        edge.isHidden = !on
        title.isHidden = compact
        setAccessibilityValue(on ? "selected" : nil)
    }

    private func ledChanged() {
        ledDot.removeAllAnimations()
        toolTip = led.map { baseTip + "\n" + $0.help } ?? baseTip   // [swshell] kept naming a device after it was unplugged
        guard let led else { ledDot.isHidden = true; needsLayout = true; return }
        ledDot.isHidden = false
        let c = (led.busy ? NSTokens.tube : NSColor(Tokens.green)).cgColor
        ledDot.backgroundColor = c
        ledDot.shadowColor = c
        if led.busy && !PerformModel.isSnapshot {
            // Stepped blink on the render server: costs the app nothing per frame.
            let a = CAKeyframeAnimation(keyPath: "opacity")
            a.values = [1, 0.3]
            a.keyTimes = [0, 0.5]
            a.calculationMode = .discrete
            a.duration = 1
            a.repeatCount = .infinity
            ledDot.add(a, forKey: "blink")
        }
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let w = bounds.width, h = bounds.height
        CATransaction.begin(); CATransaction.setDisableActions(true)
        edge.frame = CGRect(x: 0, y: 0, width: 2, height: h)
        if compact {
            icon.frame = CGRect(x: (w - 16) / 2, y: 1.5, width: 16, height: h)
            ledDot.cornerRadius = 2.5
            ledDot.frame = CGRect(x: (w - 16) / 2 + 13, y: h / 2 - 9, width: 5, height: 5)
            countLabel.frame = .zero; win.frame = .zero
        } else {
            let x0 = Tokens.s4
            icon.frame = CGRect(x: x0, y: 1.5, width: 16, height: h)
            var rx = w - Tokens.s4
            if !win.isHidden { rx -= 12; win.frame = CGRect(x: rx, y: 0, width: 12, height: h); rx -= 10 }
            if !countLabel.isHidden {
                let cw = ceil(countLabel.attributedStringValue.size().width) + 4
                countLabel.frame = CGRect(x: rx - cw + 2, y: (h - 14) / 2 + 1.5, width: cw, height: 14)   // the cell's 2 pt inset
                rx -= cw - 4 + 10
            }
            if !ledDot.isHidden {
                rx -= 6
                ledDot.cornerRadius = 3
                ledDot.frame = CGRect(x: rx, y: (h - 6) / 2, width: 6, height: 6)
                rx -= 10
            }
            let tx = x0 + 16 + 10 - 2
            title.frame = CGRect(x: tx, y: (h - 16) / 2 + 1.5, width: max(0, min(titleW, rx - 4 - tx)), height: 16)
        }
        CATransaction.commit()
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
    // Click: go there. Drag (10 pt) out of the window: that screen in its own window where it's let go; a label
    // follows the pointer meanwhile (ShellDragOut's ghost).
    private var downAt: NSPoint?
    private var ghost: ShellDragGhost?
    override func hitTest(_ p: NSPoint) -> NSView? { super.hitTest(p) == nil ? nil : self }
    override func acceptsFirstMouse(for e: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { downAt = e.locationInWindow }
    override func mouseDragged(with e: NSEvent) {
        guard let d = downAt, let w = window else { return }
        let p = e.locationInWindow
        guard dragging || hypot(p.x - d.x, p.y - d.y) >= 10 else { return }
        let sp = w.convertPoint(toScreen: p)
        let outside = !(ShellWindows.shared?.main?.frame ?? w.frame).contains(sp)
        if !dragging { ghost = UITest.isRequested ? nil : ShellDragGhost(screen: screen); dragging = true }
        ghost?.move(to: sp, outside: outside)
    }
    private var dragging = false
    override func mouseUp(with e: NSEvent) {
        defer { downAt = nil; ghost?.close(); ghost = nil; dragging = false }
        guard let w = window else { return }
        if dragging {
            let sp = w.convertPoint(toScreen: e.locationInWindow)
            guard let m = ShellWindows.shared, let main = m.main, !main.frame.contains(sp) else { return }
            let s = screen
            ShellRunLoop.next { m.open(.screen(s), at: sp) }
            return
        }
        guard downAt != nil, bounds.contains(convert(e.locationInWindow, from: nil)) else { return }
        onClick()
    }
    override func accessibilityPerformPress() -> Bool { onClick(); return true }
}

/// Green dot + "Library": Summit's own database at a glance (opening, ready, or why it didn't open).
@MainActor final class ShellConnectionBadge: NSView {
    private let dot = CALayer()
    private let label = NSTextField(labelWithString: "")
    var compact = false { didSet { label.isHidden = compact; needsLayout = true } }
    override var isFlipped: Bool { true }
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        dot.cornerRadius = 3
        dot.shadowOpacity = 1; dot.shadowRadius = 3; dot.shadowOffset = .zero
        layer?.addSublayer(dot)
        label.font = Typo.nsBody(11)
        label.textColor = NSTokens.faint
        label.lineBreakMode = .byTruncatingTail
        addSubview(label)
    }
    required init?(coder: NSCoder) { fatalError() }
    func update(_ core: CoreModel?) {
        guard let core else { return }
        let c: NSColor, t: String
        switch core.phase {
        case .ready: c = NSColor(Tokens.green); t = L("shell.db.ready", en: "DB Ready")
        case .failed: c = NSColor(Tokens.danger); t = L("shell.db.failed", en: "Database error")
        default: c = NSTokens.tube; t = L("shell.db.opening", en: "Opening…")
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        dot.backgroundColor = c.cgColor; dot.shadowColor = c.cgColor
        CATransaction.commit()
        label.stringValue = t
        if case .failed(let m) = core.phase {
            toolTip = L("shell.db.failedTip", en: "Summit's library database didn't open: {m}. Details in Settings › Library database.", ["m": m])
        } else {
            toolTip = core.paths.map { L("shell.db.tip", en: "Summit's library database: {p}", ["p": $0.db.path]) }
        }
        needsLayout = true
    }
    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        let h = bounds.height
        dot.frame = CGRect(x: compact ? (bounds.width - 6) / 2 : 0, y: (h - 6) / 2, width: 6, height: 6)
        CATransaction.commit()
        label.frame = CGRect(x: 10, y: (h - 14) / 2, width: max(0, bounds.width - 10), height: 14)
    }
}

/// Exo 2 is a variable font: SwiftUI's `.weight(.semibold)` sets its weight axis; an NSFont trait doesn't.
@MainActor enum ShellFont {
    private static var cache: [String: NSFont] = [:]
    static func exo(_ size: CGFloat, weight: CGFloat = 600) -> NSFont {
        let k = "\(size)|\(weight)"
        if let f = cache[k] { return f }
        let base = NSFont(name: "Exo 2", size: size) ?? .systemFont(ofSize: size, weight: .semibold)
        let wght = NSNumber(value: 0x77676874)   // 'wght'
        let d = base.fontDescriptor.addingAttributes([.variation: [wght: weight]])
        let f = NSFont(descriptor: d, size: size) ?? base
        cache[k] = f
        return f
    }
    static let grouped: NumberFormatter = { let f = NumberFormatter(); f.numberStyle = .decimal; return f }()
}
