import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// [aklower] Perform's browser pane in AppKit: the playlists list (PerformSidebarView), the header (title, search
// field, Matches / Shift match + options / Pairs / TAGS / Pair, legend), the track table (PerformBrowserNSTable,
// no SwiftUI around it), the footer, and the empty state. One NSView for PerformScreen's lower slot:
// `PerformBrowserPaneView`. Same look and behaviour as the SwiftUI `PerformBrowserPane` (still used by Lighting).
// Header layouts are picked arithmetically from fixed widths (cached text widths), like CachedFit did; a tempo or
// knob sweep re-checks what the header shows and changes nothing (0 layouts outside the pane). Typing goes to an
// NSTextField; the query reaches the rows through PerformBrowserState's 120 ms debounce, the rows' recompute is off
// the main thread for big libraries (unchanged).

/// FlatButtonStyle(.outline / .ghost, compact) in AppKit: label 10 pt uppercase, tracking 1, padding 8, height 22.
@MainActor
final class FlatKey: RailBox {
    enum Kind { case outline, ghost }
    var kind = Kind.outline { didSet { restyle() } }
    var active = false { didSet { if active != oldValue { restyle() } } }
    var icon: String? { didSet { if icon != oldValue { restyle() } } }
    var title = "" { didSet { if title != oldValue { restyle() } } }
    var count: String? { didSet { if count != oldValue { restyle() } } }
    var chevron = false { didSet { if chevron != oldValue { restyle() } } }
    var action: () -> Void = {}
    var help = "" { didSet { toolTip = help; setAccessibilityHelp(help) } }
    var iconPt: CGFloat = 9
    var iconSpacing: CGFloat = 6

    private let iconView = NSImageView(), chevronView = NSImageView()
    private let label = RailLabel(), countLabel = RailLabel()
    private var hover = false { didSet { if hover != oldValue { restyle() } } }
    private var pressed = false { didSet { if pressed != oldValue { restyle() } } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        layer?.cornerRadius = Tokens.radius
        layer?.borderWidth = 1
        for v in [iconView, chevronView] { v.imageScaling = .scaleNone; addSubview(v) }
        addSubview(label); addSubview(countLabel)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        restyle()
    }
    required init?(coder: NSCoder) { fatalError() }

    private var font: NSFont { RailText.label(10) }
    private var parts: [CGFloat] {
        var p: [CGFloat] = []
        if let i = icon { p.append(RailKey.symbolSize(i, iconPt, .semibold).width) }
        if !title.isEmpty { p.append(RailText.width(title, font, tracking: 1, upper: true)) }
        if let c = count { p.append(RailText.width(c, LiveFont.mono(10))) }
        if chevron { p.append(RailKey.symbolSize("chevron.down", 7.5, .bold).width) }
        return p
    }
    var width: CGFloat { parts.reduce(0, +) + CGFloat(max(parts.count - 1, 0)) * iconSpacing + 16 }

    private func restyle() {
        let fg: NSColor = kind == .ghost ? (active || hover ? NSTokens.hi : NSTokens.muted) : (active || hover ? NSTokens.hi : NSTokens.tube)
        let fill: NSColor
        let border: NSColor
        switch kind {
        case .ghost:
            fill = pressed ? NSColor(Tokens.tint(0.1)) : hover ? NSColor(Tokens.tint(0.06)) : .clear
            border = .clear
        case .outline:
            fill = active ? NSTokens.sign.withAlphaComponent(pressed ? 0.34 : 0.24) : pressed ? NSTokens.tube.withAlphaComponent(0.16) : hover ? NSTokens.tube.withAlphaComponent(0.1) : .clear
            border = active ? NSTokens.sign : NSTokens.tube.withAlphaComponent(hover ? 0.6 : 0.32)
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer?.backgroundColor = fill.cgColor
        layer?.borderColor = border.cgColor
        CATransaction.commit()
        if let i = icon { iconView.image = RailKey.symbol(i, iconPt, .semibold) }
        iconView.contentTintColor = fg; iconView.isHidden = icon == nil
        label.set(RailText.attr(title, font, fg, tracking: 1, upper: true)); label.isHidden = title.isEmpty
        if let c = count { countLabel.set(RailText.attr(c, LiveFont.mono(10), NSTokens.tube)) }
        countLabel.isHidden = count == nil
        chevronView.image = RailKey.symbol("chevron.down", 7.5, .bold)
        chevronView.contentTintColor = fg.withAlphaComponent(0.7); chevronView.isHidden = !chevron
        setAccessibilityLabel(title.isEmpty ? help : title)
        needsLayout = true
    }

    override func layout() {
        super.layout()
        var x: CGFloat = 8
        let mid = bounds.height / 2
        func img(_ v: NSImageView) {
            let s = v.image?.size ?? .zero
            v.frame = CGRect(x: x, y: (mid - s.height / 2).rounded(), width: s.width, height: s.height); x += s.width + iconSpacing
        }
        if icon != nil { img(iconView) }
        if !title.isEmpty {
            let w = RailText.width(title, font, tracking: 1, upper: true), h = ceil(font.ascender - font.descender + font.leading)
            label.frame = CGRect(x: x - 2, y: (mid - h / 2).rounded(), width: w + 6, height: h); x += w + iconSpacing
        }
        if let c = count {
            let f = LiveFont.mono(10), w = RailText.width(c, f), h = ceil(f.ascender - f.descender + f.leading)
            countLabel.frame = CGRect(x: x - 2, y: (mid - h / 2).rounded(), width: w + 4, height: h); x += w + iconSpacing
        }
        if chevron { img(chevronView) }
    }

    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { pressed = true }
    override func mouseUp(with e: NSEvent) {
        pressed = false
        if bounds.contains(convert(e.locationInWindow, from: nil)) { action() }
    }
    override func accessibilityPerformPress() -> Bool { action(); return true }
    private var area: NSTrackingArea?
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let a = area { removeTrackingArea(a) }
        let a = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self)
        addTrackingArea(a); area = a
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

/// A label that reports its text's natural size as `fittingSize` (layout tests read it as the ideal; nothing lays
/// out from it).
final class FitLabel: SmoothTextField {
    convenience init() {
        self.init(labelWithString: "")
        lineBreakMode = .byTruncatingTail
        maximumNumberOfLines = 1
        cell?.truncatesLastVisibleLine = true
    }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}
    override var fittingSize: NSSize {
        let s = attributedStringValue.size()
        return NSSize(width: ceil(s.width) + 4, height: ceil(s.height))
    }
    func set(_ a: NSAttributedString) { if attributedStringValue != a { attributedStringValue = a } }
}

/// FlatSearchField in AppKit: magnifier, a plain NSTextField (native text entry), clear button; tinted background and
/// a bottom line that turns sign-blue while focused. Esc clears.
@MainActor
final class FlatSearchView: RailBox, NSTextFieldDelegate {
    /// The field's own field editor: a text change doesn't invalidate a size up the window (AppKit's shared editor
    /// does, and the window lays out on every key).
    final class Editor: NSTextView {
        override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
        override func invalidateIntrinsicContentSize() {}
    }
    final class Cell: NSTextFieldCell {
        private var storage: NSTextStorage?
        private lazy var editor: Editor = {
            // [r33] The classic text engine: TextKit 2 puts a view per text fragment in and out on each letter, and AppKit then
            // builds the layer tree of the whole window again, hidden screens too (4-7 ms a letter).
            let c = NSTextContainer(size: NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude))
            let lm = NSLayoutManager(), text = NSTextStorage()
            text.addLayoutManager(lm); lm.addTextContainer(c)
            let e = Editor(frame: .zero, textContainer: c); e.isFieldEditor = true
            storage = text   // a text view made this way doesn't keep its storage
            return e
        }()
        override func fieldEditor(for controlView: NSView) -> NSTextView? { editor }
    }
    final class Field: NSTextField {
        override class var cellClass: AnyClass? { get { Cell.self } set {} }
        var onFocus: (Bool) -> Void = { _ in }
        // Fixed frame: typing must not invalidate a size up the hierarchy (that lays out the whole window per key).
        override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
        override func invalidateIntrinsicContentSize() {}
        override func becomeFirstResponder() -> Bool { let ok = super.becomeFirstResponder(); if ok { onFocus(true) }; return ok }
    }
    let field = Field()
    private let glass = NSImageView(), clear = NSImageView()
    private let line = CALayer()
    var onChange: (String) -> Void = { _ in }
    /// Return or ↓: on into the list.
    var onDone: (() -> Void)?
    private(set) var focused = false { didSet { if focused != oldValue { restyle() } } }
    var prompt = "" {
        didSet {
            guard prompt != oldValue else { return }
            field.placeholderAttributedString = NSAttributedString(string: prompt, attributes: [.font: RailText.body(12.5), .foregroundColor: NSTokens.faint])
            field.setAccessibilityPlaceholderValue(prompt)
        }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        layer?.cornerRadius = Tokens.radius
        layer?.borderWidth = 1
        line.actions = ["backgroundColor": NSNull(), "position": NSNull(), "bounds": NSNull()]
        layer?.addSublayer(line)
        glass.image = RailKey.symbol("magnifyingglass", 11, .semibold)
        glass.imageScaling = .scaleNone
        clear.image = RailKey.symbol("xmark.circle.fill", 11, .regular)
        clear.imageScaling = .scaleNone
        clear.contentTintColor = NSTokens.faint
        clear.toolTip = "Clear"
        addSubview(glass); addSubview(clear)
        field.isBordered = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.font = RailText.body(12.5)
        field.textColor = NSTokens.hi
        field.lineBreakMode = .byTruncatingTail
        field.cell?.isScrollable = true
        field.cell?.wraps = false
        field.delegate = self
        field.onFocus = { [weak self] _ in self?.focused = true }
        addSubview(field)
        restyle()
    }
    required init?(coder: NSCoder) { fatalError() }

    var text: String {
        get { field.stringValue }
        set { if field.stringValue != newValue, field.currentEditor() == nil { field.stringValue = newValue; restyle() } }
    }

    private func restyle() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer?.backgroundColor = NSColor(Tokens.tint(focused ? 0.07 : 0.045)).cgColor
        layer?.borderColor = (focused ? NSTokens.sign : NSTokens.line.withAlphaComponent(0.65)).cgColor
        line.backgroundColor = (focused ? NSTokens.sign : NSColor.clear).cgColor
        CATransaction.commit()
        glass.contentTintColor = focused ? NSTokens.hi : NSTokens.muted
        let empty = field.stringValue.isEmpty
        if clear.isHidden != empty { clear.isHidden = empty; needsLayout = true }
    }

    override func layout() {
        super.layout()
        let b = bounds
        line.frame = CGRect(x: 0, y: b.height - 1, width: b.width, height: 1)
        let gs = glass.image?.size ?? .zero
        glass.frame = CGRect(x: 8, y: ((b.height - gs.height) / 2).rounded(), width: gs.width, height: gs.height)
        let cs = clear.image?.size ?? .zero
        var right = b.width - 8
        if !clear.isHidden { clear.frame = CGRect(x: right - cs.width, y: ((b.height - cs.height) / 2).rounded(), width: cs.width, height: cs.height); right -= cs.width + 6 }
        let x = 8 + gs.width + 6
        let f = field.font ?? RailText.body(12.5)
        let h = ceil(f.ascender - f.descender + f.leading) + 2
        field.frame = CGRect(x: x - 2, y: ((b.height - h) / 2).rounded() + 1, width: max(right - x + 2, 10), height: h)
    }

    override func mouseDown(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        if !clear.isHidden, clear.frame.insetBy(dx: -3, dy: -3).contains(p) { set(""); return }
        window?.makeFirstResponder(field)
    }

    private func set(_ s: String) { field.stringValue = s; restyle(); onChange(s) }

    /// Idle warm-up: the clear button's symbol rasterized once (its first draw lands on the first key otherwise).
    func prewarm() {
        guard let img = clear.image else { return }
        let r = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 32, pixelsHigh: 32, bitsPerSample: 8, samplesPerPixel: 4,
                                 hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
        if let r, let ctx = NSGraphicsContext(bitmapImageRep: r) {
            NSGraphicsContext.saveGraphicsState(); NSGraphicsContext.current = ctx
            img.draw(in: CGRect(x: 0, y: 0, width: 16, height: 16))
            NSGraphicsContext.restoreGraphicsState()
        }
    }

    func controlTextDidChange(_ obj: Notification) { restyle(); onChange(field.stringValue) }
    func controlTextDidBeginEditing(_ obj: Notification) { focused = true }
    func controlTextDidEndEditing(_ obj: Notification) { focused = false }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        if sel == #selector(NSResponder.cancelOperation(_:)) { set(""); return true }
        if let onDone, sel == #selector(NSResponder.insertNewline(_:)) || sel == #selector(NSResponder.moveDown(_:)) { onDone(); return true }
        return false
    }
}

/// The browser pane.
@MainActor
final class PerformBrowserPaneView: RailBox, ShellSlicedLayout {
    let model: PerformModel
    let state: PerformBrowserState
    var library: LibraryStore? { didSet { if library !== oldValue { sidebar.library = library; scheduleRefresh() } } }
    var playlists: PlaylistStore? { didSet { if playlists !== oldValue { sidebar.playlists = playlists; scheduleRefresh() } } }
    var app: AppModel? { didSet { if app !== oldValue { sidebar.toasts = app?.toasts; sidebar.undo = app?.undoManager; scheduleRefresh() } } }
    /// The playlists list and its width (PerformScreen decides: hidden on narrow windows with the Controller panel).
    var sidebarShown = true { didSet { if sidebarShown != oldValue { needsLayout = true } } }
    /// [aklight] The header's list title (Lighting's Tracks tab hides it: its playlist menu above names the list).
    var showsTitle = true { didSet { if showsTitle != oldValue { title.isHidden = !showsTitle; layoutHeader(); needsLayout = true } } }
    var sidebarWidth: CGFloat = 200 { didSet { if sidebarWidth != oldValue { needsLayout = true } } }
    var playOnActivate = false
    /// [aklower] In PKScreenView's lower slot the pane is the whole browser area: it follows the screen's width and
    /// the "perform.side" pref (`ui` set).
    var ui: PerformScreenUI? { didSet { if ui !== oldValue { scheduleRefresh() } } }

    static weak var current: PerformBrowserPaneView?
    /// Tests: refreshes applied, and header re-layouts (a tempo sweep must cause none).
    private(set) var refreshes = 0
    private(set) var headerLayouts = 0

    let sidebar: PerformSidebarView
    private let sideLine = RailHairline()
    // header
    private let header = RailBox()
    private let title = FitLabel()
    private let headerCount = FitLabel()
    private let headerDivider = RailHairline()
    let search = FlatSearchView()
    private let matches = RailKey()
    private let nextKey = RailKey()   // [swperf]
    private let shiftKey = RailKey()
    private let shiftOptions = SidebarIconButton(symbol: "slider.horizontal.3")
    private let shiftBox = RailBox()
    private let pairs = RailKey()
    private let tags = FlatKey()
    private let pair = RailKey()
    private let legend = FitLabel()
    private var extras: NSHostingView<AnyView>?   // shift bar + tag chips (only while they have something to show)
    private let line1 = RailHairline(), line2 = RailHairline()
    // table
    // [warmups] Made at the end of init, or (`deferTable`) on first use / `makeTable()`: Perform's sliced build makes
    // the table in a slice of its own (4.7 ms of a 6.5 ms pane build).
    private var tableCoordinator: PerformBrowserTable.Coordinator?
    private var legibilityDelegate: BrowserRowLegibilityDelegate?
    private var tableScroll: NSScrollView?
    private var tableDeferred = false
    private var coordinator: PerformBrowserTable.Coordinator! { makeTable(); return tableCoordinator }
    /// Tests: the ids of the rows the table shows now.
    var shownRowIDs: [String] { coordinator.rows.map(\.id) }
    var scroll: NSScrollView! { makeTable(); return tableScroll }
    private var pendingTable: PerformBrowserNSTable?
    /// The table view and its columns, not yet in a scroll view (a slice of its own; `makeTable` finishes it).
    func prepareTable() {
        guard tableScroll == nil, pendingTable == nil else { return }
        let c = PerformBrowserTable.Coordinator(tableConfig(rows: [], match: nil, editable: nil, canReorder: false))
        c.onSelectionChanged = { [weak self] in self?.controllerRow = nil }
        tableCoordinator = c
        let t = PerformBrowserTable.makeTable(c)
        t.rowHeight = 32   // roomier +4 pt rows for calm, arm's-length scanning
        let d = BrowserRowLegibilityDelegate(forwarding: c)
        legibilityDelegate = d
        t.delegate = d
        pendingTable = t
    }
    func makeTable() {
        guard tableScroll == nil else { return }
        prepareTable()
        let cfg = tableConfig(rows: [], match: nil, editable: nil, canReorder: false)
        guard let c = tableCoordinator, let t = pendingTable else { return }
        pendingTable = nil
        let sv = PerformBrowserTable.wrap(t, c, cfg, update: !tableDeferred)   // deferred: `warmTable` updates it
        tableScroll = sv
        if footer.superview === self { addSubview(sv, positioned: .below, relativeTo: footer) } else { addSubview(sv) }
        sv.uiAnchor("br.table")
        needsLayout = true
    }
    /// [warmups] The table's first update (cold: 5.3 ms in the pane's first refresh), with the empty first config, in
    /// a slice of its own; the refresh then only applies what changed.
    func warmTable(force: Bool = true) {   // force false: the columns only (rows unchanged); true: rows + LOAD column
        coordinator.update(tableConfig(rows: [], match: nil, editable: nil, canReorder: false), force: force)
    }
    private var empty: NSHostingView<AnyView>?
    // footer
    let footer = RailBox()
    let footLeft = RailLabel(), footNote = RailLabel(), footHint = RailLabel()
    private let newFrom = FlatKey(), tagSel = FlatKey(), clearSel = FlatKey()

    /// Another screen's browser (Lighting's tab): `sidebarShown = false`, no `ui` (no Controller panel), and it
    /// doesn't take `current` (Perform's tests drive that one).
    init(model: PerformModel, state: PerformBrowserState, registerAsCurrent: Bool = true, deferTable: Bool = false) {
        self.model = model
        self.state = state
        sidebar = PerformSidebarView(state: state, model: model)
        super.init(frame: .zero)
        addSubview(sidebar); addSubview(sideLine)
        // Header.
        addSubview(header)
        for v in [title, headerCount, search, headerDivider, nextKey, matches, shiftBox, pairs, tags, pair, legend] as [NSView] { header.addSubview(v) }
        shiftBox.addSubview(shiftKey); shiftBox.addSubview(shiftOptions)
        search.onChange = { [weak self] q in self?.state.setQuery(q) }
        search.onDone = { [weak self] in self?.searchToList() }
        matches.action = { [weak self] in self?.state.onlyMatches.toggle() }
        matches.onRefuse = { [weak self] in self?.refuse(self?.matches) }
        nextKey.action = { [weak self] in self?.state.onlyNext.toggle() }
        nextKey.onRefuse = { [weak self] in self?.refuse(self?.nextKey) }
        shiftKey.action = { [weak self] in self?.state.onlyShift.toggle() }
        shiftKey.onRefuse = { [weak self] in self?.refuse(self?.shiftKey) }
        shiftOptions.toolTip = PerfShiftS.options
        shiftOptions.setAccessibilityLabel(PerfShiftS.options)
        shiftOptions.action = { [weak self] in self?.popover(PerformShiftOptions(), from: self?.shiftOptions) }
        pairs.action = { [weak self] in self?.state.onlyPairs.toggle() }
        pairs.onRefuse = { [weak self] in self?.refuse(self?.pairs) }
        tags.icon = "line.3.horizontal.decrease"; tags.iconPt = 10; tags.iconSpacing = 5; tags.chevron = true
        tags.help = TagFilterS.help
        tags.action = { [weak self] in self?.openTagFilter() }
        pair.action = { [weak self] in self?.pairAction() }
        pair.onRefuse = { [weak self] in self?.refuse(self?.pair) }
        addSubview(line1); addSubview(line2)
        // Table.
        tableDeferred = deferTable
        if !deferTable { makeTable() }
        // Footer.
        addSubview(footer)
        for v in [footLeft, footNote, footHint, newFrom, tagSel, clearSel] as [NSView] { footer.addSubview(v) }
        newFrom.title = PerfS.newFromThese; newFrom.icon = "plus"
        newFrom.action = { [weak self] in guard let self else { return }; self.newPlaylist(self.orderedSelection()) }
        tagSel.title = L("tag.selTag", en: "Tag…"); tagSel.icon = "tag"
        tagSel.help = L("tag.selTagTip", en: "Add or remove tags on these tracks") + "  (⌘T)"
        tagSel.action = { [weak self] in guard let self else { return }; TagsUI.shared.openPalette(self.orderedSelection()) }
        clearSel.title = PerfS.clear; clearSel.kind = .ghost
        clearSel.action = { [weak self] in self?.state.selection = [] }
        // Anchors (UI tests).
        header.uiAnchor("br.header"); title.uiAnchor("br.title"); search.uiAnchor("br.search")
        nextKey.uiAnchor("br.next"); matches.uiAnchor("br.matches"); shiftBox.uiAnchor("br.shift"); pairs.uiAnchor("br.pairs")
        tags.uiAnchor("perf.tagFilter"); pair.uiAnchor("br.pair"); legend.uiAnchor("br.legend")
        if registerAsCurrent { Self.current = self }
        recordsLaunch = registerAsCurrent
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleFocusBrowserSearch),
            name: Notification.Name("summit.perform.focusBrowserSearch"),
            object: nil
        )
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleCuesSaved(_:)),
            name: .summitDeckCuesSaved,
            object: nil
        )
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handlePracticeModeChanged),
            name: PracticeMode.changedNotification,
            object: nil
        )
    }
    deinit {
        NotificationCenter.default.removeObserver(self)
    }
    required init?(coder: NSCoder) { fatalError() }

    @objc private func handlePracticeModeChanged() {
        azArtTask?.cancel()
        azArtTask = nil
        azBrowserKey = nil
        headerShown = nil
        if let tv = tableScroll?.documentView as? NSTableView {
            tv.reloadData()
        }
        scheduleRefresh()
    }

    @objc private func handleCuesSaved(_ note: Notification) {
        let uid = note.userInfo?["uid"] as? String
        if uid == nil || uid == azCueNoteCache?.id {
            azCueNoteCache = nil
            azBrowserKey = nil
            scheduleRefresh()
        }
    }

    @objc private func handleFocusBrowserSearch() {
        guard let w = window, !isHiddenOrVeiled else { return }
        w.makeFirstResponder(search.field)
        search.field.currentEditor()?.selectAll(nil)
    }

    /// [aklower] A pane built ahead in idle passes (Lighting's prebuild, ≤ 4 ms a pass): run one step per pass,
    /// before or after the pane is in its window.
    /// Each step is cheap (≤ 2 ms measured, PerformLowerTests.paneBuildSteps); the pane does them itself on its
    /// first passes in a window when nobody ran them.
    func buildSteps() -> [() -> Void] {
        [
            { [weak self] in self?.refreshIfInWindow() },   // model → views; starts the rows job (off main)
            { [weak self] in self?.warmMenu() },
            { [weak self] in self?.warmField() },
            // [margins] Its frames with the table hidden (no rows), then the rows a few per pass (the frames and
            // every visible row in one pass: 3.6-4 ms), then drawn.
            { [weak self] in self?.scroll.isHidden = true },
            { [weak self] in self?.layoutWithoutRows() },
        ] + (0..<Self.rowSteps).map { _ in { [weak self] in self?.growRows() } } + [
            { [weak self] in self?.endRows(); (self?.scroll.documentView as? NSTableView)?.displayIfNeeded() },
        ]
    }
    /// The step of `buildSteps` that lays the pane out (its owner lays itself out with it).
    static let buildLayoutStep = 4
    static var buildStepCount: Int { 6 + rowSteps }
    private static let rowSteps = 8
    private var warmFull: CGFloat?
    private var warmRow = 0
    /// Its frames with the table hidden (no rows made), then the table back at height 0 for `growRows`.
    private func layoutWithoutRows() {
        if !scroll.isHidden { scroll.isHidden = true }
        layoutSubtreeIfNeeded()
        scroll.isHidden = false
        warmFull = LKWarm.shrink(scroll); warmRow = 0
    }
    /// False when the rows are all made (the table at its full height).
    @discardableResult private func growRows() -> Bool {
        guard let f = warmFull else { return false }
        if let n = LKWarm.tableRows(scroll, full: f, from: warmRow, count: 3) { warmRow = n; return true }
        warmFull = nil
        return false
    }
    /// [margins] Perform's sliced build: the first layout in slices (with the first rows in by then, its rows made in
    /// the same layout were 9.7 ms).
    private var slicedLayoutStarted = false
    func layoutSlice() -> Bool {
        if !slicedLayoutStarted { slicedLayoutStarted = true; layoutWithoutRows(); return true }
        if growRows() { return true }
        endRows()
        return false
    }
    private func endRows() {
        if let f = warmFull, scroll.frame.height < f { scroll.setFrameSize(NSSize(width: scroll.frame.width, height: f)); needsLayout = true }
        warmFull = nil
    }
    private func refreshIfInWindow() { if window != nil { refresh() } }

    // MARK: lifecycle

    private var started = false
    private weak var observedWindow: NSWindow?
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let old = observedWindow {
            NotificationCenter.default.removeObserver(self, name: NSWindow.didBecomeKeyNotification, object: old)
            observedWindow = nil
        }
        guard let w = window else {
            model.unregisterBrowserHook(id: ObjectIdentifier(self))
            return
        }
        observedWindow = w
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleWindowDidBecomeKey),
            name: NSWindow.didBecomeKeyNotification,
            object: w
        )
        // [warmups] Put in hidden (a sliced / ahead build): the first refresh in a run-loop turn of its own.
        if Prewarm.enabled, isHiddenOrVeiled { scheduleRefresh() } else { refresh() }
        // [sw-bugs] A pane built ahead (hidden) must not take the controller's LOAD / browse from the list on screen:
        // Lighting's, built at idle after launch, did. The shown one takes it (`takeController`).
        // Until any list has been shown, Perform's (also when Lighting's was built first).
        if !isHiddenOrVeiled { takeController() } else if !Self.controllerListShown, recordsLaunch || model.browserHooks.isEmpty { installHook(claim: model.browserHooks.isEmpty) }
        prewarmSearch()
        if !started, let library {
            started = true
            Task { await PerformShiftStore.shared.runDemo(model, library) }
        }
    }

    @objc private func handleWindowDidBecomeKey() {
        takeController(force: false)
    }

    /// The first focus of the search field builds the window's field editor, TextKit's caches for the font and the
    /// layout engine's variables for the field's ancestors (25–40 ms on a busy main thread: a dropped frame on the
    /// first click into Search). Done once per pane while idle instead: focus the field and give focus straight back
    /// in one run-loop pass (nothing is drawn in between), only when nobody is editing text.
    private var warmed = false
    /// Windows whose field editor is warm (one warm-up per window: Perform's and Lighting's panes share it).
    private static let warmWindows = NSHashTable<NSWindow>.weakObjects()
    /// Warm-up in two idle passes, each its own (the track menu's first build; the field editor).
    private func prewarmSearch() {
        guard !warmed else { return }
        warmed = true
        // [warmups] Two Prewarm idle steps (paced by the frame, after "menu symbols" has looked the symbols up: the
        // menu's first build alone was 21 ms in one block at launch), each in launch-gate's log. Without the scheduler
        // (UI QA), two main-loop blocks as before.
        guard Prewarm.enabled else {
            onMainLoop { [weak self] in self?.warmMenu() }
            onMainLoop { [weak self] in self?.warmField() }
            return
        }
        MenuSymbols.names += Self.menuSymbols.filter { !MenuSymbols.names.contains($0) }
        Prewarm.idle("\(launchLabel) warm menu") { [weak self] in self?.warmMenu(); return false }
        // [swshell] A piece per step (all at once took 5 ms of CPU).
        var piece = 0
        Prewarm.idle("\(launchLabel) warm field") { [weak self] in
            defer { piece += 1 }
            return self?.warmField(piece: piece) ?? false
        }
    }
    /// The pane's own track-menu items' symbols (MenuSymbols warms the shared track menu's).
    private static let menuSymbols = ["a.square", "b.square", "c.square", "d.square", "plus.rectangle.on.rectangle"]
    private var menuWarm = false
    /// The track menu's first build (its item symbols, cached after) off the first right-click.
    func warmMenu() {
        guard !menuWarm, let id = library?.tracks.first?.id else { return }
        menuWarm = true
        _ = SummitMenu.make(menuItems([id], editable: nil))
    }
    func warmField() { var i = 0; while warmField(piece: i) { i += 1 } }
    /// One piece: the clear symbol, the editor, its typesetting, the focus there and back. True: more.
    private func warmField(piece: Int) -> Bool {
        guard let w = window, !isHiddenOrVeiled else { return false }
        let r = w.firstResponder
        if r is NSText {   // someone is typing: leave it
            if Prewarm.traceLaunch { FileHandle.standardError.write(Data("[prewarm] \(launchLabel) warm field skipped (a text field is being edited)\n".utf8)) }
            return false
        }
        // The field's own editor typesets once with the field's font (the first key would otherwise pay it).
        let ed = piece == 0 ? nil : search.field.cell?.fieldEditor(for: search.field)
        switch piece {
        case 0:
            guard !Self.warmWindows.contains(w) else { return false }
            Self.warmWindows.add(w)
            search.prewarm()
            if Prewarm.enabled { return false }   // [r31] the editor and the focus: the top bar's warm-up, for every field (ShellTopBar.warmTyping)
        case 1: ed?.font = search.field.font
        case 2:
            if let ed, ed.delegate == nil {   // not editing: typing into it reaches nobody
                ed.insertText("deep house 12", replacementRange: NSRange(location: 0, length: 0))
                if let lm = ed.layoutManager, let tc = ed.textContainer { lm.ensureLayout(for: tc) }
                ed.string = ""
                ed.undoManager?.removeAllActions(withTarget: ed.textStorage as Any)
            }
        default:
            // Focus there and back in one step: a key pressed in between must not land in the field.
            if w.makeFirstResponder(search.field) {
                search.field.currentEditor()?.selectedRange = NSRange(location: 0, length: 0)
                search.layoutSubtreeIfNeeded()   // the field and its editor only (not the window: Lighting's is big)
                w.makeFirstResponder(r)
            }
            return false
        }
        return true
    }

    private var recordsLaunch = false
    private(set) var lastRefreshMs = 0.0   // [swlib] UI QA
    private var launchRecords = 0
    /// [trims2] The name its first refreshes go into Prewarm's log under (launch-gate prints them).
    var launchLabel = "browser pane"

    private var scheduled = false
    func scheduleRefresh() {
        guard !scheduled else { return }
        if tableDeferred, tableScroll == nil, window == nil { return }   // [warmups] its window refreshes it (sliced build)
        scheduled = true
        onMainLoop { [weak self] in self?.refresh() }
    }

    static let diag = ProcessInfo.processInfo.environment["AKLOWER_DIAG"] != nil
    func refresh() {
        scheduled = false
        let t0 = CACurrentMediaTime()
        defer {
            let ms = (CACurrentMediaTime() - t0) * 1000
            lastRefreshMs = ms
            if Self.diag { print(String(format: "[aklower] pane refresh %.2f ms", ms)) }
            // [trims2] Perform's pane: its first refreshes (into the window at launch, the first rows landing) are
            // launch work outside Prewarm's queue; launch-gate counts them through the log.
            // [warmups] The refresh that puts the first rows into the shown pane is first content, not a warm-up
            // (Prewarm.content: its own launch-gate budget).
            if recordsLaunch, rowsLandedNow { Prewarm.content("\(launchLabel) first rows", ms) }
            else if recordsLaunch, launchRecords < 4 { launchRecords += 1; Prewarm.record("\(launchLabel) refresh \(launchRecords)", ms) }
            rowsLandedNow = false
        }
        withObservationTracking { apply() } onChange: { [weak self] in
            onMainLoop { self?.scheduleRefresh() }
        }
    }


    // MARK: model → views

    private var match: PerformMatchRef? {
        model.matchReference.map { PerformMatchRef(bpm: $0.bpm.map { ($0 * 2).rounded() / 2 }, key: $0.key) }
    }
    private var editablePlaylist: Playlist? {
        if case .playlist(let id) = state.source, let p = playlists?.playlist(id), !p.isRekordboxMirror, !p.isSmart { return p }
        return nil
    }
    private var sourceName: String {
        switch state.source {
        case .all: return PerfS.allTracks
        case .liked: return PerfS.liked
        case .playlist(let id): return playlists?.playlist(id)?.name ?? PerfS.allTracks
        case .rekordbox(let k): return playlists?.rbPlaylists.first { $0.key == k }?.name ?? "rekordbox"
        }
    }

    /// What the header shows; equal → nothing to do (a tempo sweep lands here).
    struct HeaderShown: Equatable {
        var title = "", trackCount = 0, legend = "", legendShift = false, legendHelp = ""
        var matchesLit = false, matchesReason: String?
        var nextLit = false, nextReason: String?
        var shiftLit = false, shiftReason: String?
        var pairsLit = false, pairsReason: String?
        var tagCount = 0
        var pairLit = false, pairReason: String?, pairHelp = ""
        var width: CGFloat = 0
    }
    private var headerShown: HeaderShown?
    private var rowsShown: [Track]?
    private var rowsLanded = false, rowsLandedNow = false
    private var footerShown: String?
    private var shiftTask: (AnyHashable, Task<Void, Never>)?
    private var extrasKey: String?
    private var offersKey = ""
    private let decksFollow = DecksFollow()

    private static func sameRows(_ a: [Track], _ b: [Track]?) -> Bool {
        guard let b, a.count == b.count else { return false }
        if a.isEmpty { return true }
        return a.withUnsafeBufferPointer { ap in b.withUnsafeBufferPointer { bp in ap.baseAddress == bp.baseAddress } }
    }

    private func apply() {
        guard let library, let playlists, let app else { return }
        refreshes += 1
        if let ui {   // the browser area's own choices (PerformLowerArea's)
            let narrow = ui.width < 1000
            let side = PKPrefs.shared.side
            sidebarShown = side
            sidebarWidth = narrow ? 170 : 200
        }
        let practiceMode = PracticeMode.shared.enabled
        let match = self.match
        let shift = PerformShiftStore.shared
        // Rows.
        let rows = state.rows(library, playlists, genres: model.genres, match: match)
        if !rowsLanded, !rows.isEmpty, !isHiddenOrVeiled { rowsLanded = true; rowsLandedNow = true }
        let editable = editablePlaylist
        let canReorder = editable != nil && !state.isComputing && state.sort.column == nil && state.sort.ascending && state.appliedQuery.isEmpty
            && !state.onlyMatches && !state.onlyShift && !state.onlyNext
        coordinator.update(tableConfig(rows: rows, match: match, editable: editable, canReorder: canReorder), force: false)
        if !Self.sameRows(rows, rowsShown) {
            rowsShown = rows
            if let tv = tableScroll?.documentView as? NSTableView {
                BrowserRowLegibilityDelegate.enhanceVisibleRows(in: tv)
            }
        }
        // Shift matches: recompute when the reference, the options or the library change.
        let shiftRef = shift.reference(model, library)
        let qkey: AnyHashable = shiftRef.map { AnyHashable(shift.query(for: $0, revision: library.revision)) } ?? AnyHashable(0)
        if shiftTask?.0 != qkey {
            shiftTask?.1.cancel()
            let rev = library.revision, core = app.core.core
            shiftTask = (qkey, Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(60))
                guard !Task.isCancelled else { return }
                await shift.refresh(shiftRef, revision: rev, core: core)
            })
        }
        if shift.pinRequest != state.seenPin { let s = state; onMainLoop { s.seenPin = shift.pinRequest; s.onlyShift = true } }
        // Header.
        var hs = HeaderShown()
        hs.title = sourceName
        hs.trackCount = rows.count
        if state.onlyShift, let r = shift.ref {
            hs.legend = PerfShiftS.legend(r); hs.legendShift = true; hs.legendHelp = PerfShiftS.legendHelp(r)
        } else if state.onlyNext, let d = model.reference {
            hs.legend = PerfNextS.legend(d); hs.legendHelp = PerfNextS.help
        } else if let m = model.matchReference {
            hs.legend = PerfS.greenFits(m.deck)
            if practiceMode {
                hs.legendHelp = PerfS.greenFits(m.deck) + (m.key.map { " (key \($0) or a neighbor)." } ?? ".")
            } else {
                hs.legendHelp = PerfS.greenFits(m.deck) + " " + PerfS.refDetail(m.bpm, m.key) + ". " + PerfS.matchRowHelp
            }
        }
        hs.matchesLit = state.onlyMatches; hs.matchesReason = match == nil ? PerfS.matchesNoDeck : nil
        hs.nextLit = state.onlyNext; hs.nextReason = model.reference == nil ? PerfNextS.noDeck : nil
        hs.shiftLit = state.onlyShift; hs.shiftReason = app.core.core == nil ? PerfShiftS.noCore : shiftRef == nil ? PerfShiftS.noDeck : nil
        let anyDeck = model.trackIDs.contains { $0 != nil }
        hs.pairsLit = state.onlyPairs; hs.pairsReason = anyDeck || state.onlyPairs ? nil : PairS.filterNoDeck
        hs.tagCount = state.tagFilter.count
        let two = PairsUI.shared.playingPair(model)
        hs.pairLit = two.flatMap { t in model.trackIDs[t.a].flatMap { a in model.trackIDs[t.b].map { app.pairs.pair(from: a, to: $0) != nil } } } ?? false
        hs.pairReason = two == nil ? PairS.needTwo : nil
        hs.pairHelp = two.map { PairS.rememberHelp($0.a, $0.b) } ?? PairS.needTwo
        hs.width = bounds.width
        if state.query != search.text { search.text = state.query }
        if hs != headerShown { headerShown = hs; applyHeader(hs) }
        // Shift bar / tag chips (SwiftUI, only while they have something to say).
        let offers = shift.offers(model)
        let wantsExtras = shift.pinned != nil || state.tagFilter.isActive
        let ek = wantsExtras ? "\(shift.pinned ?? "")|\(state.tagFilter.count)" : ""
        if ek != extrasKey { extrasKey = ek; setExtras(wantsExtras); needsLayout = true }
        let ok = offers.isEmpty ? "" : "\(offers.map(\.deck))"
        if ok != offersKey { offersKey = ok; setOffers(offers.count); needsLayout = true }
        // Footer.
        let sel = state.selection.count
        let fk = "\(sel)|\(rows.count)|\(editable != nil)|\(canReorder)|\(state.isPlaylist)"
        if fk != footerShown { footerShown = fk; applyFooter(n: rows.count, selected: sel, editable: editable != nil, canReorder: canReorder) }
        // Empty state.
        let showEmpty = rows.isEmpty && !state.isComputing
        let emptyKey = showEmpty ? "\(app.coreFailed)|\(state.appliedQuery)|\(state.tagFilter.isActive)|\(state.onlyPairs)|\(state.onlyShift)|\(state.onlyMatches)|\(state.onlyNext ? nextEmptyKey : "")|\(editable != nil)|\(state.source.key)" : ""
        if emptyKey != lastEmptyKey { lastEmptyKey = emptyKey; setEmpty(showEmpty ? emptyView(editable: editable) : nil) }
        _ = TagsUI.shared.store?.revision
        if model.az?.live == true && model.isControllerBrowser(ObjectIdentifier(self)) {
            pushXdjAzBrowser(rows: rows)
        }
    }
    private var lastEmptyKey: String?

    private func tableConfig(rows: [Track], match: PerformMatchRef?, editable: Playlist?, canReorder: Bool) -> PerformBrowserTable {
        let state = self.state, model = self.model
        let playlists = self.playlists
        let shift = PerformShiftStore.shared
        let playingMask = (0..<PerformModel.maxDecks).reduce(0) { acc, d in acc | (model.decks[d].playing ? (1 << d) : 0) }
        return PerformBrowserTable(
            rows: rows, selectionRows: state.selectionRows, showIndex: state.isPlaylist || state.onlyShift || state.onlyNext, reorderable: canReorder, acceptsDrops: editable != nil,
            selection: Binding(get: { state.selection }, set: { [weak self] sel in
                state.selection = sel
                self?.controllerRow = nil
                if !sel.isEmpty { self?.takeController(force: true) }
            }),
            sort: Binding(get: { state.sort }, set: { state.sort = $0 }),
            match: match, onDeck: model.trackIDs, genres: model.genres,
            onActivate: { [playOnActivate] in model.loadToFreeDeck($0.id, play: playOnActivate) },
            onLoad: { t, d in model.load(t.id, deck: d) },
            onReorder: { [library] from, to in   // (rows are the playlist without the songs that are missing)
                guard let playlists, let library, let p = editable.flatMap({ playlists.playlist($0.id) }) else { return }
                playlists.setTracks(p.id, PlaylistLogic.reorder(p.ids, visible: { library.index(of: $0) != nil }, positions: from, to: to), action: "Reorder Playlist")
            },
            onDropIDs: { ids, row in
                guard let p = editable else { return }
                let at = row < rows.count ? (p.ids.firstIndex(of: rows[row].id) ?? p.ids.count) : p.ids.count
                playlists?.add(ids, to: p.id, at: at)
            },
            onDelete: { ids in if let p = editable { playlists?.remove(trackIDs: ids, from: p.id) } },
            menu: { [weak self] ids in self?.menuItems(ids, editable: editable) ?? [] }, decks: decksFollow.value(model.deckCount, after: model.deckCount >= 6 ? 0.075 : 0.05) { [weak self] in self?.refresh() },
            shift: shift.table, shiftColumn: state.onlyShift,
            pairsRev: app?.pairs.revision ?? 0, playedRev: PerformPlayed.shared.revision,
            next: state.onlyNext ? PerformBrowserState.nextQuery(match) : nil,
            showTags: BrowseModel.shared.showTags,
            playingMask: playingMask)
    }

    // MARK: header

    /// [r31] The header's cold costs (symbols, texts) in slices of their own, ahead of the first refresh. [r38] Three:
    /// half the keys, the other half, their places (4.1 ms in one).
    func warmHeader(_ part: Int) {
        guard headerShown == nil else { return }
        var hs = HeaderShown()
        hs.title = sourceName; hs.width = bounds.width
        if part == 2 { headerShown = hs }
        applyHeader(hs, part: part)
    }

    /// `part` nil: all of it.
    private func applyHeader(_ hs: HeaderShown, part: Int? = nil) {
        if part ?? 0 == 0 { applyKeys(hs) }
        if part ?? 1 == 1 { applyPairKeys(hs) }
        if part ?? 2 == 2 { layoutHeader() }
    }
    private func applyKeys(_ hs: HeaderShown) {
        title.set(RailText.attr(hs.title, RailText.body(13, .semibold), NSTokens.hi))
        headerCount.set(RailText.attr(PerfS.nTracks(hs.trackCount), LiveFont.mono(11), NSTokens.muted))
        matches.face = RailKey.Face(title: PerfS.matchesTitle, icon: "checkmark.seal", lit: hs.matchesLit, color: NSColor(Tokens.green),
                                    enabled: hs.matchesReason == nil, height: 24)
        matches.alphaValue = hs.matchesLit ? 1.0 : hs.matchesReason == nil ? 0.78 : 0.45
        matches.help = hs.matchesReason.map { "\(PerfS.matchesHelp)\n\($0)" } ?? PerfS.matchesHelp
        nextKey.face = RailKey.Face(title: PerfNextS.title, icon: "forward.end", lit: hs.nextLit, color: NSTokens.sign, enabled: hs.nextReason == nil, height: 24)
        nextKey.alphaValue = hs.nextLit ? 1.0 : hs.nextReason == nil ? 0.78 : 0.45
        nextKey.help = hs.nextReason.map { "\(PerfNextS.help)\n\($0)" } ?? PerfNextS.help
        shiftKey.face = RailKey.Face(title: PerfShiftS.title, icon: "arrow.up.and.down.text.horizontal", lit: hs.shiftLit, color: PerformShiftColor.ns,
                                     enabled: hs.shiftReason == nil, height: 24)
        shiftKey.alphaValue = hs.shiftLit ? 1.0 : hs.shiftReason == nil ? 0.78 : 0.45
        shiftOptions.alphaValue = hs.shiftLit ? 1.0 : 0.72
        shiftKey.help = hs.shiftReason.map { "\(PerfShiftS.help)\n\($0)" } ?? PerfShiftS.help
    }
    private func applyPairKeys(_ hs: HeaderShown) {
        pairs.face = RailKey.Face(title: PairS.filter, icon: "link.circle", lit: hs.pairsLit, color: NSColor(Tokens.cyan), enabled: hs.pairsReason == nil, height: 24)
        pairs.alphaValue = hs.pairsLit ? 1.0 : hs.pairsReason == nil ? 0.78 : 0.45
        pairs.help = hs.pairsReason.map { "\(PairS.filterHelp)\n\($0)" } ?? PairS.filterHelp
        tags.kind = hs.tagCount > 0 ? .outline : .ghost
        tags.active = hs.tagCount > 0
        tags.count = hs.tagCount > 0 ? "\(hs.tagCount)" : nil
        pair.face = RailKey.Face(title: PairS.button, icon: "link", lit: hs.pairLit, color: NSColor(Tokens.cyan), enabled: hs.pairReason == nil, height: 24)
        pair.alphaValue = hs.pairLit ? 1.0 : hs.pairReason == nil ? 0.78 : 0.45
        pair.help = hs.pairReason.map { "\(hs.pairHelp)\n\($0)" } ?? hs.pairHelp
        legend.set(RailText.attr(hs.legend, RailText.body(11), hs.legendShift ? PerformShiftColor.ns : NSColor(Tokens.green)))
        legend.toolTip = hs.legendHelp.isEmpty ? nil : hs.legendHelp
    }

    private var labelsMode = true
    private var headerHeight: CGFloat = 42

    /// Which of CachedFit's six layouts fits (0: words + legend … 5: two rows, short prompt), then the frames.
    private func layoutHeader() {
        guard let hs = headerShown else { return }
        headerLayouts += 1
        let avail = header.bounds.width - 2 * Tokens.s3
        let titleW = showsTitle ? min(RailText.width(hs.title, RailText.body(13, .semibold)), 200) : 0
        let countText = PerfS.nTracks(hs.trackCount)
        let countW = RailText.width(countText, LiveFont.mono(11))
        let countGap: CGFloat = showsTitle ? 8 : 0
        let titleGroupW = titleW + countGap + countW
        let dividerW: CGFloat = 1
        let legendW = hs.legend.isEmpty ? 0 : RailText.width(hs.legend, RailText.body(11))
        func keys(_ labels: Bool) -> (w: CGFloat, items: [(NSView, CGFloat, CGFloat)]) {
            for k in [nextKey, matches, shiftKey, pairs, pair] {
                var f = k.face
                f.title = labels ? (k === nextKey ? PerfNextS.title : k === matches ? PerfS.matchesTitle : k === shiftKey ? PerfShiftS.title : k === pairs ? PairS.filter : PairS.button) : ""
                k.face = f
            }
            tags.title = labels ? TagFilterS.button : ""
            let shiftW = shiftKey.keyWidth + 4 + 27
            let items: [(NSView, CGFloat, CGFloat)] = [(nextKey, nextKey.keyWidth, 24), (matches, matches.keyWidth, 24), (shiftBox, shiftW, 25), (pairs, pairs.keyWidth, 24),
                                                       (tags, tags.width, 22), (pair, pair.keyWidth, 24)]
            let sp = labels ? Tokens.s2 : 6
            return (items.reduce(0) { $0 + $1.1 } + CGFloat(items.count - 1) * sp, items)
        }
        func promptW(_ short: Bool) -> CGFloat { RailText.width(short ? PerfS.searchShort : PerfS.searchPrompt, RailText.body(12.5)) + 42 }
        var mode = 5
        for m in 0..<4 {
            let labels = m < 2, legendOn = m == 0, short = m == 3
            let sp = labels ? Tokens.s3 : Tokens.s2
            let k = keys(labels)
            var need = titleGroupW + sp + promptW(short) + sp + dividerW + sp + k.w
            if legendOn && legendW > 0 { need += sp + legendW }
            if need <= avail { mode = m; break }
        }
        // [swperf] A narrow panel's second row can't hold every key: Next goes up beside the search field.
        let nextUp = mode == 5 && keys(false).w > avail ? nextKey.keyWidth + Tokens.s2 : 0
        if mode == 5 && titleGroupW + Tokens.s2 + promptW(false) + nextUp <= avail { mode = 4 }
        let labels = mode < 2, legendOn = mode == 0 && legendW > 0, short = mode == 3 || mode == 5
        labelsMode = labels
        let k = keys(labels)
        let sp = labels ? Tokens.s3 : Tokens.s2
        let keySp: CGFloat = labels ? Tokens.s2 : 6
        search.prompt = short ? PerfS.searchShort : PerfS.searchPrompt
        if UIAnchors.enabled { UIAnchors.ideals["br.search.prompt"] = CGSize(width: promptW(short) - 42, height: 15) }
        // Shift box: key + options button.
        shiftKey.frame = CGRect(x: 0, y: 0.5, width: shiftKey.keyWidth, height: 24)
        shiftOptions.frame = CGRect(x: shiftKey.keyWidth + 4, y: 0, width: 27, height: 25)
        let tf = RailText.body(13, .semibold)
        let titleH = ceil(tf.ascender - tf.descender + tf.leading)
        let cf = LiveFont.mono(11)
        let countH = ceil(cf.ascender - cf.descender + cf.leading)
        var x = Tokens.s3
        if mode < 4 {
            headerHeight = 42
            let mid: CGFloat = 21
            let used = titleGroupW + sp + promptW(short) + sp + dividerW + sp + k.w + (legendOn ? sp + legendW : 0)
            let extraRoom = max(0, avail - used)
            // Let the primary search box breathe slightly when extra width is available.
            let sw = promptW(short) + min(extraRoom, 80)
            if showsTitle {
                title.frame = CGRect(x: x - 2, y: (mid - titleH / 2).rounded(), width: titleW + 4, height: titleH)
                x += titleW + countGap
            }
            headerCount.frame = CGRect(x: x - 2, y: (mid - countH / 2).rounded() + 0.5, width: countW + 4, height: countH)
            x += countW + sp
            search.frame = CGRect(x: x, y: mid - 14, width: sw, height: 28); x += sw + sp
            headerDivider.isHidden = false
            headerDivider.frame = CGRect(x: x, y: (mid - 7).rounded(), width: dividerW, height: 14); x += dividerW + sp
            for (v, w, h) in k.items { v.frame = CGRect(x: x, y: (mid - h / 2).rounded(), width: w, height: h); x += w + keySp }
            legend.isHidden = !legendOn
            if legendOn { legend.frame = CGRect(x: x + (sp - keySp) - 2, y: (mid - 7).rounded(), width: legendW + 4, height: 14) }
        } else {
            headerHeight = 6 + 28 + 6 + 25 + 6
            let mid1: CGFloat = 6 + 14
            headerDivider.isHidden = true
            if showsTitle {
                title.frame = CGRect(x: x - 2, y: (mid1 - titleH / 2).rounded(), width: titleW + 4, height: titleH)
                x += titleW + countGap
            }
            headerCount.frame = CGRect(x: x - 2, y: (mid1 - countH / 2).rounded() + 0.5, width: countW + 4, height: countH)
            x += countW + Tokens.s2
            let sw = min(300, max(promptW(short), avail - (x - Tokens.s3) - nextUp))
            search.frame = CGRect(x: x, y: 6, width: sw, height: 28)
            if nextUp > 0 { nextKey.frame = CGRect(x: x + sw + Tokens.s2, y: 8, width: nextKey.keyWidth, height: 24) }
            x = Tokens.s3
            let mid2: CGFloat = 6 + 28 + 6 + 12.5
            for (v, w, h) in k.items where nextUp == 0 || v !== nextKey { v.frame = CGRect(x: x, y: (mid2 - h / 2).rounded(), width: w, height: h); x += w + 6 }
            legend.isHidden = true
        }
    }

    // MARK: layout

    override func layout() {
        let t0 = CACurrentMediaTime()
        defer { if Self.diag { print(String(format: "[aklower] pane layout %.2f ms", (CACurrentMediaTime() - t0) * 1000)) } }
        super.layout()
        let b = bounds
        let px = 1 / (window?.backingScaleFactor ?? 2)
        var x: CGFloat = 0
        sidebar.isHidden = !sidebarShown; sideLine.isHidden = !sidebarShown
        if sidebarShown {
            sidebar.frame = CGRect(x: 0, y: 0, width: sidebarWidth, height: b.height)
            sideLine.frame = CGRect(x: sidebarWidth, y: 0, width: px, height: b.height)
            x = sidebarWidth + px
        }
        let w = b.width - x
        let oldW = header.frame.width
        header.frame = CGRect(x: x, y: 0, width: w, height: headerHeight)
        if oldW != w { layoutHeader(); header.frame.size.height = headerHeight }
        var y = headerHeight
        if let e = extras {
            let h = extrasHeight
            e.frame = CGRect(x: x, y: y, width: w, height: h); y += h
        }
        line1.frame = CGRect(x: x, y: y, width: w, height: px); y += px
        let low = b.height < 170, footH: CGFloat = low ? 0 : 26   // six decks in a low window: tracks before their count
        if footer.isHidden != low { footer.isHidden = low; line2.isHidden = low }
        // The offers come by themselves: under the list, so its rows stay where they are.
        let offH = offersBar == nil ? 0 : min(offersHeight, max(0, b.height - y - px - footH - 56))
        scroll.frame = CGRect(x: x, y: y, width: w, height: max(0, b.height - y - px - footH - offH))
        offersBar?.frame = CGRect(x: x, y: scroll.frame.maxY, width: w, height: offH)
        empty?.frame = scroll.frame
        line2.frame = CGRect(x: x, y: scroll.frame.maxY + offH, width: w, height: px)
        footer.frame = CGRect(x: x, y: line2.frame.maxY, width: w, height: footH)
        if footerW != w { footerW = w; positionHint() }
    }
    private var footerW: CGFloat = -1

    // MARK: extras / empty (SwiftUI, shown rarely)

    /// Created once and kept while wanted (its content observes the shift store / tag filter itself; tearing a
    /// hosting view down costs a layout-engine teardown on the main thread). Height measured when what it shows
    /// changes, not per layout.
    private var extrasHeight: CGFloat = 0
    private func setExtras(_ on: Bool) {
        guard on else { extras?.removeFromSuperview(); extras = nil; extrasHeight = 0; return }
        if let e = extras { e.frame.size.width = max(e.frame.width, 1); extrasHeight = e.fittingSize.height; return }
        guard let app else { return }
        let state = self.state, model = self.model
        let v = VStack(spacing: 0) {
            PerformShiftBar(model: model, state: state, offered: false)
            if state.tagFilter.isActive {
                Hairline(color: Tokens.lineSoft)
                TrackFilterChips(filter: Binding(get: { state.tagFilter }, set: { state.tagFilter = $0 }))
            }
        }
        .environment(app).environment(app.library).environment(app.playlists)
        let h = NSHostingView(rootView: AnyView(v))
        h.sizingOptions = []
        addSubview(h)
        extras = h
        extrasHeight = h.fittingSize.height
    }

    /// "Fits when sped up": the bar under the list.
    private(set) var offersBar: NSHostingView<AnyView>?
    private var offersHeight: CGFloat = 0
    private func setOffers(_ n: Int) {
        guard n > 0, let app else { offersBar?.removeFromSuperview(); offersBar = nil; offersHeight = 0; return }
        if offersBar == nil {
            let h = NSHostingView(rootView: AnyView(PerformShiftBar(model: model, state: state, pin: false)
                .environment(app).environment(app.library).environment(app.playlists)))
            h.sizingOptions = []
            h.clipsToBounds = true
            addSubview(h)
            offersBar = h
        }
        offersHeight = CGFloat(n) * PerformShiftBar.rowHeight
    }

    private func setEmpty(_ v: AnyView?) {
        empty?.removeFromSuperview(); empty = nil
        guard let v else { return }
        let h = NSHostingView(rootView: v)
        h.sizingOptions = []
        addSubview(h, positioned: .above, relativeTo: scroll)
        h.frame = scroll.frame
        empty = h
    }

    private var nextEmptyKey: String { "\(model.reference.flatMap { model.trackIDs[$0] } ?? "")|\(TagsUI.shared.store?.revision ?? 0)" }

    private func emptyView(editable: Playlist?) -> AnyView {
        if let app, app.coreFailed {
            return AnyView(EmptyState(L("core.failedTitle", en: "Summit's library database didn't open"), symbol: "exclamationmark.triangle",
                                      message: L("core.performEmpty", en: "The decks, controllers and lights work, but there are no tracks to load until it does."),
                                      actionTitle: L("core.performFix", en: "Fix this")) { [weak app] in app?.router.go(.settings, "database") })
        }
        let state = self.state, model = self.model
        let source = sourceName
        if !state.appliedQuery.isEmpty {
            return AnyView(EmptyState(PerfS.noMatchTitle, symbol: "magnifyingglass", message: PerfS.noMatch(state.appliedQuery, source),
                                      actionTitle: state.source == .all ? nil : PerfS.searchAll) { state.source = .all })
        } else if state.tagFilter.isActive {
            return AnyView(EmptyState(L("tf.noMatchTitle", en: "No tracks with these tags"), symbol: "line.3.horizontal.decrease",
                                      message: L("tf.noMatchMsg", en: "Nothing in this list matches the tag / BPM filter."),
                                      actionTitle: TagFilterS.clear) { state.tagFilter = TrackFilter(mode: state.tagFilter.mode) })
        } else if state.onlyPairs {
            return AnyView(EmptyState(PairS.noPairsTitle, symbol: "link", message: model.trackIDs.contains { $0 != nil } ? PairS.noPairsLoaded : PairS.filterNoDeck,
                                      actionTitle: PairS.filterOff) { state.onlyPairs = false })
        } else if state.onlyShift {
            return AnyView(EmptyState(PerfShiftS.noFitsTitle, symbol: "arrow.up.and.down.text.horizontal",
                                      message: PerformShiftStore.shared.ref == nil ? PerfShiftS.noDeck : PerfShiftS.noFits,
                                      actionTitle: PerfShiftS.off) { state.onlyShift = false })
        } else if state.onlyNext {
            let q = PerformBrowserState.nextQuery(match)
            let r = q.map { PerformNextRank.ref($0.refID, $0.tags) }
            return AnyView(EmptyState(PerfNextS.noneTitle, symbol: "forward.end",
                                      message: q.map { PerfNextS.none($0.refTitle, tagged: r.map { !$0.feeling.isEmpty || !$0.groove.isEmpty } ?? false) } ?? PerfNextS.noDeck,
                                      actionTitle: PerfNextS.off) { state.onlyNext = false })
        } else if state.onlyMatches {
            return AnyView(EmptyState(PerfS.noFitsTitle, symbol: "checkmark.seal", message: PerfS.noFits, actionTitle: PerfS.matchesOff) { state.onlyMatches = false })
        } else if editable != nil {
            return AnyView(EmptyState(PerfS.emptyPlaylistTitle, symbol: "music.note.list", message: PerfS.emptyPlaylist))
        } else if state.source == .liked {
            return AnyView(EmptyState(PerfS.noLikedTitle, symbol: "heart", message: PerfS.noLiked))
        }
        return AnyView(EmptyState(PerfS.nothingHere, symbol: "tray"))
    }

    // MARK: footer

    private func applyFooter(n: Int, selected: Int, editable: Bool, canReorder: Bool) {
        let f = RailText.body(11)
        var x = Tokens.s3
        let mid: CGFloat = 13
        func text(_ l: RailLabel, _ s: String, _ c: NSColor) {
            let w = RailText.width(s, f)
            l.set(RailText.attr(s, f, c)); l.isHidden = false
            l.frame = CGRect(x: x - 2, y: (mid - 7).rounded(), width: w + 4, height: 14); x += w + Tokens.s3
        }
        for v in [footNote, newFrom, tagSel, clearSel] as [NSView] { v.isHidden = true }
        if selected >= 2 {
            text(footLeft, PerfS.nSelected(selected), NSTokens.tube)
            for k in [newFrom, tagSel, clearSel] {
                k.isHidden = false
                k.frame = CGRect(x: x, y: 2, width: k.width, height: 22); x += k.width + Tokens.s3
            }
        } else {
            text(footLeft, PerfS.nTracks(n), NSTokens.muted)
            if editable { text(footNote, canReorder ? PerfS.dragReorder : PerfS.sortToReorder, NSTokens.faint) }
            else if state.isPlaylist { text(footNote, PerfS.readOnly, NSTokens.faint) }
        }
        footLeftEnd = x
        positionHint()
    }

    private var footLeftEnd: CGFloat = 0
    private var hintObs: PKObservation?
    /// The hint that fits whole, or none (re-checked whenever the footer's width changes).
    private func positionHint() {
        let f = RailText.body(11), mid: CGFloat = 13
        let room = footer.bounds.width - Tokens.s3 - footLeftEnd
        // [mixfocus] How to pick and load is the footer's tooltip once a deck is loaded: it only teaches an empty screen.
        if hintObs == nil { hintObs = PKObservation { [weak self] in self?.positionHint() } }   // follows the decks
        let teach = !(0..<model.deckCount).contains { model.decks[$0].loaded }
        if footer.toolTip != PerfS.footerHint { footer.toolTip = PerfS.footerHint }
        let hint = teach ? [PerfS.footerHint, PerfS.footerHintShort].first { RailText.width($0, f) <= room } : nil
        footHint.isHidden = hint == nil
        if let hint {
            let w = RailText.width(hint, f)
            footHint.set(RailText.attr(hint, f, NSTokens.faint))
            footHint.frame = CGRect(x: footer.bounds.width - Tokens.s3 - w - 2, y: (mid - 7).rounded(), width: w + 4, height: 14)
        }
    }

    // MARK: actions

    private func refuse(_ k: RailKey?) {
        guard let k else { return }
        let lines = k.help.split(separator: "\n")
        model.refuse(nil, lines.count > 1 ? String(lines.last!) : k.help)
    }

    private func pairAction() {
        guard let app else { return }
        let two = PairsUI.shared.playingPair(model)
        let lit = headerShown?.pairLit ?? false
        _ = app
        if !lit { PairsUI.shared.rememberPlaying(model) }
        else if let t = two, let id = model.trackIDs[t.b] { PairsUI.shared.open(id) }
    }

    /// Return or ↓ in the search field: the first track found is picked and the list has the keys (Return again loads it).
    /// The rows come a moment after the last letter: wait for them, unless the hand has gone elsewhere.
    private func searchToList(_ tries: Int = 40) {
        guard let w = window, search.field.currentEditor() != nil else { return }
        let settled = state.appliedQuery == state.query
        if settled { refresh() }   // (asks for the rows; small lists have them at once)
        if !settled || state.isComputing {
            if tries > 0 { DispatchQueue.main.asyncAfter(deadline: .now() + 0.025) { [weak self] in self?.searchToList(tries - 1) } }
            return
        }
        guard let t = scroll.documentView as? NSTableView, t.numberOfRows > 0 else { return }
        w.makeFirstResponder(t)
        t.selectRowIndexes([0], byExtendingSelection: false)
        t.scrollRowToVisible(0)
    }

    private let openPopover = FramedPopover()
    private weak var openFrom: NSView?
    private func popover(_ content: some View, from v: NSView?) {
        guard let v, let app else { return }
        if openPopover.isShown { openPopover.close(); return }
        if openPopover.justClosed, openFrom === v { return }
        openFrom = v
        openPopover.show(AnyView(content.environment(app).environment(app.library).environment(app.playlists)), from: v)
    }

    private func openTagFilter() {
        let state = self.state
        popover(TrackFilterPopover(filter: Binding(get: { state.tagFilter }, set: { state.tagFilter = $0 }),
                                   referenceBPM: model.matchReference?.bpm), from: tags)
    }

    private func ownRows() -> [String] {
        guard let library, let playlists else { return [] }
        let m = model.matchReference.map { PerformMatchRef(bpm: $0.bpm.map { ($0 * 2).rounded() / 2 }, key: $0.key) }
        return state.rowIDs(state.rows(library, playlists, genres: model.genres, match: m))
    }

    private func hasVisibleSelection() -> Bool {
        let sel = state.selection
        guard !sel.isEmpty else { return false }
        return ownRows().contains(where: sel.contains)
    }

    /// [sw-bugs] The controller's LOAD, browse and TRACK SEARCH act on this list (its screen or tab was just shown).
    func takeController(force: Bool = false) {
        guard window != nil, !isHiddenOrVeiled else { return }
        Self.controllerListShown = true
        let id = ObjectIdentifier(self)
        let shouldClaim = force || hasVisibleSelection() || !model.hasVisibleBrowserSelection(excluding: id)
        installHook(claim: shouldClaim)
        if shouldClaim, model.az?.live == true {
            azBrowserKey = nil
            if let rows = rowsShown {
                pushXdjAzBrowser(rows: rows)
            }
        }
    }
    private static var controllerListShown = false

    private func installHook(claim: Bool = true) {
        if recordsLaunch || PerformBrowserState.current == nil {
            PerformBrowserState.current = state
        }
        guard library != nil, playlists != nil else { return }
        let state = self.state
        let hook = PerformBrowserHook(
            id: ObjectIdentifier(self),
            isVisible: { [weak self] in
                guard let self else { return false }
                return self.window != nil && !self.isHiddenOrVeiled
            },
            rows: { [weak self] in self?.ownRows() ?? [] },
            selection: { [state] in state.selection },
            select: { [weak self, state] id in self?.controllerRow = nil; state.selection = [id]; self?.reveal(id) },
            row: { [weak self, state] in
                guard let self, let (row, id) = self.controllerRow, state.selection == [id] else { return nil }
                let rows = self.ownRows()
                guard rows.indices.contains(row), rows[row] == id else { return nil }
                return row
            },
            selectRow: { [weak self, state] row in
                guard let self else { return }
                let rows = self.ownRows()
                guard rows.indices.contains(row) else { return }
                let id = rows[row]
                self.controllerRow = (row, id)
                state.selection = [id]
                self.reveal(id, row: row)
            },
            back: { [weak self, state] in
                guard !state.query.isEmpty else { return false }
                state.setQuery("")
                self?.search.text = ""
                return true
            },
            onAzLive: { [weak self] in
                guard let self else { return }
                self.azBrowserKey = nil
                if let rows = self.rowsShown {
                    self.pushXdjAzBrowser(rows: rows)
                } else {
                    self.refresh()
                }
            })
        model.registerBrowserHook(hook, claim: claim)
    }
    /// The row the controller's knob picked last (a song that is in the list twice has two).
    private var controllerRow: (row: Int, id: String)?
    private var azBrowserKey: String?
    private var azCueNoteCache: (id: String, album: String, summary: String)?
    private var azArtTrackID: String?
    private var azArtData: Data?
    private var azArtTask: Task<Void, Never>?

    /// Format cue labels/notes/count and track comment for the XDJ-AZ `0x3a` album slot;
    /// falls back to `fallbackAlbum` only when no cue notes or comment exist.
    nonisolated private static func formatCueNote(coreTrack: CoreTrack?, fallbackAlbum: String) -> String {
        guard let ct = coreTrack else { return fallbackAlbum }
        var parts: [String] = []
        let hot = ct.cues.filter { $0.kind == "hot" }.sorted { ($0.slot ?? 99) < ($1.slot ?? 99) }
        let namedHot = hot.compactMap { c -> String? in
            guard let name = c.name?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty else { return nil }
            let letter = c.slot.map { performPadLetter($0) } ?? "?"
            return "\(letter):\(name)"
        }
        if !namedHot.isEmpty {
            parts.append(namedHot.joined(separator: " "))
        } else if !hot.isEmpty {
            parts.append(hot.count == 1 ? "1 cue" : "\(hot.count) cues")
        }
        let mem = ct.cues.filter { $0.kind == "memory" }
        let namedMem = mem.compactMap { c -> String? in
            guard let name = c.name?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty else { return nil }
            return name
        }
        if !namedMem.isEmpty {
            parts.append(namedMem.joined(separator: " · "))
        } else if !mem.isEmpty && parts.isEmpty {
            parts.append(mem.count == 1 ? "1 mem" : "\(mem.count) mem")
        }
        if let comment = ct.comment?.trimmingCharacters(in: .whitespacesAndNewlines), !comment.isEmpty {
            parts.append(comment)
        }
        return parts.isEmpty ? fallbackAlbum : parts.joined(separator: " · ")
    }

    private func cueNoteSummaryCached(for track: Track) -> (summary: String, cached: Bool) {
        if let c = azCueNoteCache, c.id == track.id, c.album == track.album {
            return (c.summary, true)
        }
        return (track.album, false)
    }

    /// Push up to 11 rows centered around the selected track, plus detailed metadata and thumbnail
    /// artwork, to the XDJ-AZ 10.1" Software Control screen.
    private func pushXdjAzBrowser(rows: [Track]) {
        guard let engine = model.engine, model.az?.live == true else { return }
        let title = sourceName.isEmpty ? "SUMMIT" : sourceName
        guard !rows.isEmpty else {
            let key = "\(title)|empty"
            guard key != azBrowserKey else { return }
            azBrowserKey = key
            azCueNoteCache = nil
            azArtTask?.cancel()
            azArtTrackID = nil
            azArtData = nil
            engine.setXdjAzBrowser(title: title, rows: [], detail: nil, artwork: nil)
            return
        }
        let selIdx: Int
        if let (row, id) = controllerRow, rows.indices.contains(row), rows[row].id == id, state.selection.contains(id) {
            selIdx = row
        } else if let idx = rows.firstIndex(where: { state.selection.contains($0.id) }) {
            selIdx = idx
        } else {
            selIdx = 0
        }
        let winSize = 11
        let start = max(0, min(selIdx - winSize / 2, max(0, rows.count - winSize)))
        let end = min(rows.count, start + winSize)
        let slice = rows[start..<end]
        let selTrack = rows[selIdx]

        let practiceMode = PracticeMode.shared.enabled
        let tagNames = TagsUI.shared.store?.display(selTrack.id).map(\.name) ?? []
        let genre = tagNames.isEmpty ? (model.genres[selTrack.id] ?? "") : tagNames.joined(separator: ", ")
        let (album, cueCached) = cueNoteSummaryCached(for: selTrack)
        let bpmKey = practiceMode ? "" : (selTrack.bpm.map(String.init) ?? "")
        let keyText = selTrack.key ?? ""
        let windowKey = "\(title)|\(selIdx)|\(slice.map(\.id).joined(separator: ","))|\(genre)|\(album)|\(bpmKey)|\(keyText)|\(practiceMode ? 1 : 0)"
        guard windowKey != azBrowserKey else { return }
        azBrowserKey = windowKey

        let azRows = slice.enumerated().map { offset, t in
            XdjAzBrowserRow(
                text: t.title,
                bpm: practiceMode ? nil : t.bpm.map(Float.init),
                key: Engine.keyCode(t.key),
                selected: (start + offset) == selIdx,
                folder: false
            )
        }
        let detail = XdjAzBrowserDetail(
            title: selTrack.title,
            artist: selTrack.artist,
            album: album,
            genre: genre,
            durationS: selTrack.dur,
            bpm: practiceMode ? nil : selTrack.bpm.map(Float.init),
            keyText: keyText,
            rating: selTrack.liked ? 5 : 0,
            colorId: 0
        )
        // Keep the prior thumbnail while fetching the new track's art (avoid blank flash).
        engine.setXdjAzBrowser(title: title, rows: azRows, detail: detail, artwork: azArtData, preencoded: true)

        if azArtTrackID != selTrack.id || !cueCached {
            azArtTask?.cancel()
            azArtTrackID = selTrack.id
            let wantID = selTrack.id
            let fallbackAlbum = selTrack.album
            let api = app?.api
            let core = app?.core.core
            azArtTask = Task.detached(priority: .userInitiated) { [weak self, weak engine, api, core] in
                try? await Task.sleep(for: .milliseconds(60))
                guard !Task.isCancelled else { return }
                let fetchedAlbum: String? = cueCached ? nil : {
                    let ct = try? core?.track(uid: wantID)
                    return Self.formatCueNote(coreTrack: ct, fallbackAlbum: fallbackAlbum)
                }()
                let raw = try? await api?.data("/art/\(wantID)", query: ["s": "160"], timeout: 2)
                guard !Task.isCancelled else { return }
                let jpeg: Data? = raw.flatMap { data in
                    if let j160 = Engine.jogArtwork(data, side: 160), j160.count <= Int(UInt16.max) { return j160 }
                    if let j120 = Engine.jogArtwork(data, side: 120), j120.count <= Int(UInt16.max) { return j120 }
                    return nil
                }
                guard !Task.isCancelled else { return }
                await MainActor.run { [weak self, weak engine] in
                    guard let self, let engine, self.azArtTrackID == wantID, self.azBrowserKey == windowKey, self.model.az?.live == true else { return }
                    let finalAlbum = fetchedAlbum ?? album
                    if let fetchedAlbum {
                        self.azCueNoteCache = (id: wantID, album: fallbackAlbum, summary: fetchedAlbum)
                    }
                    let hadArt = self.azArtData != nil
                    self.azArtData = jpeg
                    if jpeg != nil || hadArt || finalAlbum != album {
                        let updated = XdjAzBrowserDetail(
                            title: detail.title,
                            artist: detail.artist,
                            album: finalAlbum,
                            genre: detail.genre,
                            durationS: detail.durationS,
                            bpm: detail.bpm,
                            keyText: detail.keyText,
                            rating: detail.rating,
                            colorId: detail.colorId
                        )
                        engine.setXdjAzBrowser(title: title, rows: azRows, detail: updated, artwork: jpeg, preencoded: true)
                    }
                }
            }
        }
    }
    private func hookRows() -> [String] { model.browserHook?.rows() ?? [] }

    /// [swperf] Keeps a row picked from the controller on screen, with two rows of the list ahead of it.
    func reveal(_ id: String, row: Int? = nil) {
        guard let t = scroll.documentView as? NSTableView, let r = row.flatMap({ coordinator.trackID(at: $0) == id ? $0 : nil }) ?? coordinator.rowsOf[id]?.first,
              r < t.numberOfRows else { return }
        let vis = t.rows(in: t.visibleRect)
        t.scrollRowToVisible(r < vis.location + vis.length / 2 ? max(r - 2, 0) : min(r + 2, t.numberOfRows - 1))
        t.scrollRowToVisible(r)
    }

    private func orderedSelection() -> [String] {
        guard let library, let playlists else { return [] }
        return state.rows(library, playlists, genres: model.genres, match: match).map(\.id).filter { state.selection.contains($0) }
    }

    private func menuItems(_ ids: [String], editable: Playlist?) -> [TrackMenuItem] {
        guard let app else { return [] }
        var leading: [TrackMenuItem] = []
        var extra: [TrackMenuItem] = []
        let model = self.model
        if let first = ids.first {
            for d in 0..<model.deckCount {
                leading.append(.action(PerfS.loadOn(d), symbol: "\(performDeckLetter(d).lowercased()).square") { model.load(first, deck: d) })
            }
            extra.append(.action(PerfS.newFromSelection(ids.count), symbol: "plus.rectangle.on.rectangle") { [weak self] in self?.newPlaylist(ids) })
        }
        let played = PerformPlayed.shared   // [swperf]
        if ids.contains(where: { played.at[$0] != nil }) {
            extra.append(.action(PerformPlayed.forgetTitle, symbol: "arrow.uturn.backward.circle") { played.forget(ids) })
            extra.append(.action(PerformPlayed.forgetAllTitle, symbol: "xmark.circle") { [weak self] in
                let old = played.at
                played.forgetAll()
                self?.app?.toasts.show(PerformPlayed.cleared, undo: { played.restore(old) })
            })
        }
        if let p = editable {
            let pl = playlists
            extra.append(.action(PerfS.removeFrom(p.name), symbol: "minus.circle", key: "⌫") { pl?.remove(trackIDs: Set(ids), from: p.id) })
        }
        return app.trackMenu(ids, leadingExtra: leading, extra: extra)
    }

    private func newPlaylist(_ ids: [String]) {
        guard let playlists, let app else { return }
        let state = self.state
        Task { await PerformSidebar.createPlaylist(ids: ids, playlists: playlists, state: state, toasts: app.toasts) }
    }
}

/// Forwards `NSTableViewDelegate` to `PerformBrowserTable.Coordinator` while upgrading row typography and ink
/// for arm's-length track scanning (brighter semibold titles, clean secondary artist/BPM/key columns).
@MainActor
private final class BrowserRowLegibilityDelegate: NSObject, NSTableViewDelegate {
    weak var target: PerformBrowserTable.Coordinator?
    private static let titleFont = NSFont.systemFont(ofSize: 13, weight: .semibold)
    private static let artistFont = NSFont.systemFont(ofSize: 12.5, weight: .regular)
    private static let metricFont = NSFont.monospacedDigitSystemFont(ofSize: 12.5, weight: .medium)
    private static let secondaryInk = NSTokens.text.withAlphaComponent(0.76)
    private static let metricInk = NSTokens.text.withAlphaComponent(0.84)

    init(forwarding target: PerformBrowserTable.Coordinator) {
        self.target = target
        super.init()
    }

    static func enhance(_ rv: FastRowView) {
        rv.lineBox = 18
        var cells = rv.cells
        var changed = false
        for i in cells.indices {
            switch cells[i].column.rawValue {
            case "title":
                if cells[i].font != titleFont { cells[i].font = titleFont; changed = true }
                if cells[i].color == NSTokens.text { cells[i].color = NSTokens.hi; changed = true }
            case "artist":
                if cells[i].font != artistFont { cells[i].font = artistFont; changed = true }
                if cells[i].color == NSTokens.muted { cells[i].color = secondaryInk; changed = true }
            case "bpm", "key":
                if cells[i].font != metricFont { cells[i].font = metricFont; changed = true }
                if cells[i].color == NSTokens.muted { cells[i].color = metricInk; changed = true }
            default:
                break
            }
        }
        if changed { rv.cells = cells }
    }

    static func enhanceVisibleRows(in table: NSTableView) {
        table.enumerateAvailableRowViews { rv, _ in
            if let fast = rv as? FastRowView { enhance(fast) }
        }
    }

    func tableViewColumnDidResize(_ n: Notification) { target?.tableViewColumnDidResize(n) }
    func tableView(_ tv: NSTableView, viewFor tc: NSTableColumn?, row: Int) -> NSView? { target?.tableView(tv, viewFor: tc, row: row) }
    func tableView(_ tv: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        let rv = target?.tableView(tv, rowViewForRow: row)
        if let fast = rv as? FastRowView { Self.enhance(fast) }
        return rv
    }
    func tableView(_ tv: NSTableView, typeSelectStringFor tc: NSTableColumn?, row: Int) -> String? {
        target?.tableView(tv, typeSelectStringFor: tc, row: row)
    }
    func tableViewSelectionDidChange(_ n: Notification) { target?.tableViewSelectionDidChange(n) }
}

/// SwiftUI host (until akdecks' AppKit PerformScreen takes `PerformBrowserPaneView` directly).
struct PerformBrowserPaneHost: NSViewRepresentable {
    let model: PerformModel
    let state: PerformBrowserState
    var sidebarShown: Bool
    var sidebarWidth: CGFloat
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists
    @Environment(AppModel.self) private var app
    func makeNSView(context: Context) -> PerformBrowserPaneView { PerformBrowserPaneView(model: model, state: state) }
    func updateNSView(_ v: PerformBrowserPaneView, context: Context) {
        v.library = library; v.playlists = playlists; v.app = app
        v.sidebarShown = sidebarShown; v.sidebarWidth = sidebarWidth
    }
}
