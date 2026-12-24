import AppKit
import SummitObjC
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [aklib] Songs / Liked pane in AppKit (SongsPane's look): summary line + sort (Songs), group strip (Grouped), the
// track table (TrackTableController, no SwiftUI), the A–Z strip, empty states, the selection bar.

@MainActor
final class LibSongsPane: LKView {
    let tab: BrowseModel.Tab
    private weak var owner: LibraryViewController?
    private var app: AppModel? { owner?.app }
    private var browse: BrowseModel { BrowseModel.shared }

    private let summary = LKLabel()
    private let sort = LKSegmented<BrowseModel.SongSort>()
    private let turn = RowStage.Turn()
    private let summaryLine = LKHairline(NSTokens.lineSoft)
    private var groups: LibGroupStripView?
    private let groupsLine = LKHairline(NSTokens.lineSoft)
    private let letters = LibLetterStrip()
    private let empty = LKEmptyState()
    private let selBar = LibSelectionBar()

    private(set) var tracks: [Track] = []
    private var indices: [Int] = []   // theirs in the library
    private(set) var selection = Set<String>()
    private var headerSort: TrackSort?
    private var reveal: String?
    private var columns: [TrackColumn] = []
    private var showLetters = false
    private var showEmpty = false
    private var showGroups = false
    private var lastFilter = ""
    /// Set by the controller: off screen (screen hidden or another tab).
    var tablesHidden = false { didSet { if tablesHidden != oldValue { tableNow?.view.isHidden = showEmpty || tablesHidden } } }

    /// [aklight] A veiled pane (Liked's, kept under the shown tab) takes no clicks.
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard !NSView.isVeiled(self), let v = super.hitTest(point) else { return nil }
        // [r33] The other table is there but not shown, and may lie above: the click is the shown table's. (Release 32
        // answered it with the pane itself, and clicks on songs did nothing.)
        if let s = spare?.table.view, v.isDescendant(of: s) {
            guard let t = tableNow?.view, !t.isHidden else { return self }
            return t.hitTest(superview.map { convert(point, from: $0) } ?? point) ?? self
        }
        return v
    }

    init(owner: LibraryViewController, tab: BrowseModel.Tab) {
        self.owner = owner
        self.tab = tab
        super.init(frame: .zero)
        layer?.backgroundColor = NSTokens.bg.cgColor
        [summary, summaryLine, groupsLine, letters, empty, selBar].forEach(addSubview)
        if tab == .songs {
            addSubview(sort)
            sort.options = BrowseModel.SongSort.allCases.map { ($0, $0.title) }
            sort.toolTip = Strings.libSortTip
            sort.onSelect = { [weak self] s in
                guard let self else { return }
                self.turn.next { [weak self] in
                    guard let self else { return }
                    self.browse.songSort = s
                    self.headerSort = nil
                    if s != .grouped { self.browse.trackFilter.group = nil }
                }
            }
        }
        letters.onJump = { [weak self] i in self?.jump(toLibraryIndex: i) }
        selBar.onClear = { [weak self] in self?.setSelection([]) }
        groupsLine.isHidden = true
        empty.isHidden = true
    }
    required init?(coder: NSCoder) { fatalError() }

    /// The table for the current columns (Tags / Added change the columns and their saved widths: a new table, as the
    /// SwiftUI pane's `.id(name)` did).
    private var tableNow: TrackTableController?
    private var tableName = ""

    private func makeTable(_ cols: [TrackColumn], name: String) -> TrackTableController {
        let label = LibraryQueue.label(tab)
        let tab = tab
        let t = TrackTableController(TrackTableSpec(
            columns: cols, autosaveName: name,
            onSelect: { [weak self] s in self?.selectionFromTable(s) },
            onSort: { [weak self] s in self?.headerSort = s; self?.needsLayout = true; self?.updateLetters() },
            onActivate: { [weak self] t, list in self.flatMap { $0.app }.map { LibraryActions(model: $0).play(t, in: list, label: label) } },
            onToggleLike: { [weak self] t in self?.app?.library.toggleLike(t.id) },
            onDelete: tab == .liked ? { [weak self] ids in self?.unlike(ids) } : nil,
            menu: { [weak self] ids in self?.app.map { LibraryActions(model: $0).menu(ids) } ?? [] }))
        return t
    }

    func apply() {
        guard let owner, let app else { return }
        let library = app.library
        let listed = browse.listResult(tab, library)
        // [r32] The other table gets the new list while still veiled, and shows in the next frame: both in one was 10 ms.
        if RowStage.live, !swapReady, let s = spare, tableNow != nil, tableTags == browse.showTags,
           s.name == columns(added: tab == .songs && (browse.shownSort(tab) ?? browse.songSort) == .added).1 {
            swapReady = true
            s.table.update { $0.tracks = listed.tracks }
            // [r35] At the size it will have: Grouped brings its strip and drops the letters, and a new width there drew every
            // row again in the frame that showed them.
            let f = listFrame(groups: tab == .songs && browse.songSort == .grouped, letters: listed.firsts != nil && !listed.tracks.isEmpty)
            if s.table.view.frame != f { s.table.view.isHidden = tablesHidden; s.table.view.frame = f }
            swapRows(s.table, from: 0)
            return
        }
        let filter = tab == .liked ? browse.likedFilter : browse.filter
        let filtering = !filter.isEmpty
        tracks = listed.tracks; indices = listed.indices
        // Summary.
        let spelled = listed.spelled.map { L("lib.spelled", en: "Nothing matches as typed. Showing “{x}”", ["x": $0]) + " · " } ?? ""
        // [swlib] Before the library is there: no count and no "no matches", never a false 0.
        let known = library.state.isLoaded
        summary.set(NSAttributedString(string: !known ? "" : spelled + L("nTracks", ["n": tracks.count.formatted()]) + " · " + Track.format(seconds: Double(listed.seconds)),
                                       attributes: [.font: LibSongsPane.summaryFont, .foregroundColor: NSTokens.muted]))
        if tab == .songs, !turn.pending { sort.selection = browse.songSort }
        // Group strip.
        showGroups = tab == .songs && browse.songSort == .grouped
        if showGroups, groups == nil { let g = LibGroupStripView(); g.uiAnchor("lib.groups"); addSubview(g); groups = g }
        if showGroups, let s = TagsUI.shared.store { groups?.apply(library: app.library, store: s) }
        groups?.isHidden = !showGroups
        groupsLine.isHidden = !showGroups
        // Columns: those of the list shown (a sort's list lands a frame later, and its table comes with it).
        let (cols, name) = columns(added: tab == .songs && (browse.shownSort(tab) ?? browse.songSort) == .added)
        if name != tableName || tableNow == nil {
            let old = tableNow, focused = old.map { o in (window?.firstResponder as? NSView)?.isDescendant(of: o.view) == true } ?? false
            let t: TrackTableController
            if let s = spare, s.name == name { t = s.table; NSView.veiled(t.view, false) } else {
                spare?.table.view.removeFromSuperview()
                t = makeTable(cols, name: name)
                addSubview(t.view, positioned: .below, relativeTo: letters)
            }
            t.view.isHidden = tablesHidden
            // [r32] The other table stays, veiled: Added has its own column, and going to or from it made a new table and
            // all its rows in one frame (10-15 ms). Not after the Tags column came or went.
            if let old, tableTags == browse.showTags { NSView.veiled(old.view, true); spare = (tableName, old) } else { old?.view.removeFromSuperview(); spare = nil }
            tableNow = t
            tableName = name
            tableTags = browse.showTags
            headerSort = nil
            if focused, let d = t.view.documentView { window?.makeFirstResponder(d) }
        }
        warmSpare()
        // Keep the selection to rows still listed when the filter changed.
        if filter != lastFilter {
            lastFilter = filter
            if !selection.isEmpty {
                let rows = BrowseModel.places(selection, in: indices, library)
                selection = selection.filter { rows[$0] != nil }
            }
        }
        showEmpty = tracks.isEmpty
        if showEmpty {
            if tab == .liked && !filtering {
                empty.set(L("noLiked"), symbol: "heart", message: Strings.libNoLikedMsg, actionTitle: L("lib.songsTab", en: "Songs")) { [weak owner] in
                    owner?.router.go(.library, BrowseModel.Tab.songs.rawValue)
                }
            } else {
                let tab = tab
                empty.set(L("noMatches"), symbol: "line.3.horizontal.decrease", message: Strings.libNoMatchMsg, actionTitle: Strings.libClearFilter) {
                    let b = BrowseModel.shared
                    if tab == .liked { b.likedFilter = "" } else { b.filter = "" }
                    b.trackFilter = TrackFilter(mode: b.trackFilter.mode)
                }
            }
        }
        empty.isHidden = !showEmpty || !known
        tableNow?.view.isHidden = showEmpty || tablesHidden
        pushTable()
        updateLetters(listed.firsts)
        updateSelectionBar()
        needsLayout = true
    }

    private func columns(added: Bool) -> ([TrackColumn], String) {
        var cols: [TrackColumn] = [.index, .liked, .title, .artist, .album]
        if browse.showTags { cols.append(.tags) }
        cols += [.bpm, .key, .time]
        if added { cols.append(.added) }
        return (cols, "library.\(tab.rawValue)" + (added ? ".added" : "") + (cols.contains(.tags) ? ".tags" : ""))
    }

    /// [r32] Songs' other table (with or without the Added column), kept veiled.
    private var spare: (name: String, table: TrackTableController)?
    private var tableTags = false
    private var spareAsked = false
    /// The other table has the list now being shown (see `apply`).
    private var swapReady = false
    /// [r33] …and its rows drawn, a few per frame, before it is shown (all of them in the frame that showed it: 10-12 ms).
    private func swapRows(_ t: TrackTableController, from: Int) {
        SummitVeilActing(0.1)
        ShellRunLoop.after(0.009) { [weak self] in
            guard let self, self.swapReady else { return }
            if self.spare?.table === t, let tv = t.view.documentView as? NSTableView, let next = RowStage.drawVeiled(tv, from: from) {
                self.swapRows(t, from: next)
            } else { self.apply(); self.swapReady = false }
        }
    }
    /// Made ahead at idle, then its rows a few per step.
    private func warmSpare() {
        guard Prewarm.enabled, KeptScreensHost.Container.softHide, tab == .songs, spare == nil, !spareAsked, !tracks.isEmpty else { return }
        spareAsked = true
        let tags = browse.showTags
        Prewarm.idle("songs other table") { [weak self] in
            guard let self else { return false }
            self.spareAsked = false
            guard self.spare == nil, tags == self.browse.showTags, let now = self.tableNow, !now.view.frame.isEmpty else { return false }
            let (cols, name) = self.columns(added: !self.tableName.contains(".added"))
            let t = self.makeTable(cols, name: name)
            t.view.isHidden = true
            t.view.frame = NSRect(x: 0, y: now.view.frame.minY, width: now.view.frame.width, height: 0)
            NSView.veiled(t.view, true)
            self.addSubview(t.view, positioned: .below, relativeTo: now.view)   // under the shown one
            self.spare = (name, t)
            Prewarm.idle("songs other table fill") { [weak self] in
                guard let self, self.spare?.table === t else { return false }
                t.update { $0.tracks = self.tracks }
                t.view.isHidden = false
                var row = 0
                Prewarm.idle("songs other table rows") { [weak self] in
                    guard let self, self.spare?.table === t, let full = self.tableNow?.view.frame.height,
                          let next = LKWarm.tableRows(t.view, full: full, from: row) else { return false }
                    row = next
                    return true
                }
                return false
            }
            return false
        }
    }

    private var firsts: [(String, Int)]?
    private func updateLetters(_ f: [(String, Int)]?? = nil) {
        if let f { firsts = f }
        showLetters = !showEmpty && headerSort == nil && firsts != nil
        letters.isHidden = !showLetters
        if showLetters, let firsts { letters.set(firsts) }
        needsLayout = true
    }

    private func pushTable() {
        guard let t = tableNow else { return }
        t.update { s in
            s.tracks = tracks
            s.selection = selection
            s.sort = headerSort
            s.playingID = owner?.playingID
            s.revealID = reveal
        }
    }

    var displayed: TrackTableController? { tableNow }

    /// [aklib] Made ahead (hidden): lay out, make the visible rows' row and cell views and draw them into their layers,
    /// so the first show creates and draws nothing.
    func warm() {
        layoutSubtreeIfNeeded()
        if let t = tableNow { LKWarm.table(t.view) }
    }
    /// [aklight] The table `warm` fills, for a few rows per Prewarm step (LibraryViewController).
    var warmScrolls: [NSScrollView] { tableNow.map { [$0.view] } ?? [] }

    private func selectionFromTable(_ s: Set<String>) {
        let wasBar = selection.count > 1
        selection = s
        if wasBar != (s.count > 1) || s.count > 1 { updateSelectionBar() }
        owner?.paneSelectionChanged(self)
    }

    func setSelection(_ s: Set<String>) {
        selection = s
        tableNow?.update { $0.selection = s }
        updateSelectionBar()
        owner?.paneSelectionChanged(self)
    }

    private func updateSelectionBar() {
        let on = selection.count > 1
        if on, let app {
            let ids = BrowseModel.places(selection, in: indices, app.library).sorted { $0.value < $1.value }.map(\.key)
            selBar.set(ids: ids, app: app)
        }
        if selBar.isHidden == on { selBar.isHidden = !on; needsLayout = true }
    }

    /// Liked › Delete: unlike the selected songs, as one undo step, with a toast that undoes it.
    private func unlike(_ ids: Set<String>) {
        guard let app else { return }
        let gone = ids.filter { app.library.isLiked($0) }
        guard !gone.isEmpty else { return }
        let um = app.undoManager
        um.beginUndoGrouping()
        for id in gone { app.library.setLiked(id, false) }
        um.endUndoGrouping()
        um.setActionName(Strings.libUnlike)
        setSelection([])
        app.toasts.show(Strings.libUnlikedN(gone.count), undo: { um.undo() })
    }

    /// Bring a row to the top of the table: reveal it, then a row a screen further down.
    private func jump(toLibraryIndex i: Int) {
        guard let t = app?.library.track(at: i), let k = tracks.firstIndex(where: { $0.id == t.id }) else { return }
        reveal = t.id
        pushTable()
        let below = tracks[min(k + 18, tracks.count - 1)].id
        DispatchQueue.main.async { [weak self] in self?.reveal = below; self?.pushTable() }
    }

    /// Where the table goes (see `layout`).
    private func listFrame(groups: Bool, letters: Bool) -> NSRect {
        let px = 1 / max(1, window?.backingScaleFactor ?? 2)
        let y = 34 + px + (groups ? 32 + px : 0)
        return NSRect(x: 0, y: y, width: bounds.width - (letters ? 18 : 0), height: max(0, bounds.height - y - (selBar.isHidden ? 0 : 39)))
    }

    override func layout() {
        super.layout()
        let w = bounds.width, px = 1 / max(1, window?.backingScaleFactor ?? 2)
        var y: CGFloat = 0
        summary.place(in: NSRect(x: 16, y: 0, width: w - 32 - (tab == .songs ? sort.width + 12 : 0), height: 34), font: RailText.body(11))
        if tab == .songs {
            let sw = sort.width
            sort.frame = NSRect(x: w - 16 - sw, y: (34 - sort.height) / 2, width: sw, height: sort.height)
        }
        y = 34
        summaryLine.frame = NSRect(x: 0, y: y, width: w, height: px); y += px
        if showGroups, let g = groups {
            g.frame = NSRect(x: 0, y: y, width: w, height: 32); y += 32
            groupsLine.frame = NSRect(x: 0, y: y, width: w, height: px); y += px
        }
        let barH: CGFloat = selBar.isHidden ? 0 : 39
        let listR = NSRect(x: 0, y: y, width: w, height: max(0, bounds.height - y - barH))
        if showEmpty {
            empty.frame = listR
        } else {
            let tf = listFrame(groups: showGroups && groups != nil, letters: showLetters)
            if let t = tableNow, t.view.frame != tf { t.view.frame = tf }
            if showLetters { letters.frame = NSRect(x: listR.maxX - 18, y: listR.minY, width: 18, height: listR.height) }
        }
        if !selBar.isHidden { selBar.frame = NSRect(x: 0, y: bounds.height - 39, width: w, height: 39) }
    }
}

extension LibSongsPane {
    /// `Typo.small.monospacedDigit()`: Inter 11 with tabular digits.
    static let summaryFont: NSFont = {
        let base = RailText.body(11)
        let d = base.fontDescriptor.addingAttributes([.featureSettings: [[NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
                                                                          NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector]]])
        return NSFont(descriptor: d, size: base.pointSize) ?? base
    }()
}

// MARK: - A–Z strip

/// The A–Z jump strip (LetterStrip): every letter that fits at 16 pt (else every 2nd / 3rd …), leading hairline.
final class LibLetterStrip: LKView {
    var onJump: (Int) -> Void = { _ in }
    private var firsts: [(String, Int)] = []
    private var shown: [(String, Int)] = []
    private let line = LKHairline(NSTokens.lineSoft)

    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        addSubview(line)
        toolTip = Strings.libJumpTip
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(Strings.libJumpTip)
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(_ f: [(String, Int)]) {
        guard f.count != firsts.count || !zip(f, firsts).allSatisfy({ $0.0 == $1.0 && $0.1 == $1.1 }) else { return }
        firsts = f
        needsLayout = true
    }
    override func layout() {
        super.layout()
        line.frame = NSRect(x: 0, y: 0, width: 1 / max(1, window?.backingScaleFactor ?? 2), height: bounds.height)
        let fit = max(1, Int((bounds.height - 8 - 8) / 16))
        let step = max(1, Int((Double(firsts.count) / Double(fit)).rounded(.up)))
        shown = firsts.enumerated().filter { $0.offset % step == 0 }.map(\.element)
        rebuildAX()
        needsDisplay = true
    }
    private var top: CGFloat { 4 + max(0, (bounds.height - 8 - CGFloat(shown.count) * 16) / 2) }
    override func draw(_ dirtyRect: NSRect) {
        let y0 = top
        for (k, l) in shown.enumerated() {
            let a = LKText.label(l.0, 9.5, NSTokens.muted, tracking: 0, upper: false)
            let s = a.size()
            a.draw(at: NSPoint(x: ((18 - s.width) / 2).rounded(), y: y0 + CGFloat(k) * 16 + ((16 - s.height) / 2).rounded()))
        }
    }
    override func mouseDown(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        let k = Int((p.y - top) / 16)
        if shown.indices.contains(k) { onJump(shown[k].1) }
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    private func rebuildAX() {
        let y0 = top
        setAccessibilityChildren(shown.enumerated().map { k, l in
            let el = LibLetterAX(strip: self, index: l.1)
            el.setAccessibilityRole(.button)
            el.setAccessibilityLabel(l.0)
            el.setAccessibilityFrameInParentSpace(NSRect(x: 0, y: bounds.height - (y0 + CGFloat(k + 1) * 16), width: 18, height: 16))
            el.setAccessibilityParent(self)
            return el
        })
    }
}

private final class LibLetterAX: NSAccessibilityElement {
    weak var strip: LibLetterStrip?
    let index: Int
    init(strip: LibLetterStrip, index: Int) { self.strip = strip; self.index = index; super.init() }
    override func accessibilityPerformPress() -> Bool {
        MainActor.assumeIsolated { strip?.onJump(index) }
        return true
    }
}

// MARK: - selection bar

/// SelectionBar: hairline, "N SELECTED", Play · Tag… · Add to playlist (native menu) · Clear (Esc).
final class LibSelectionBar: LKView {
    private let line = LKHairline()
    private let count = LKLabel()
    private let play = LKButton(Strings.libSelPlay, icon: "play.fill", compact: true)
    private let tagB = LKButton(L("tag.selTag", en: "Tag…"), icon: "tag", compact: true)
    private let add = LKButton(L("ctx.addpl"), kind: .primary, compact: true)
    private let clear = LKButton(L("clearSel"), kind: .ghost, compact: true)
    var onClear: () -> Void = {}
    private var ids: [String] = []
    private weak var app: AppModel?

    override init(frame: NSRect) {
        super.init(frame: frame)
        isHidden = true
        [line, count, play, tagB, add, clear].forEach(addSubview)
        play.action = { [weak self] in if let s = self, let a = s.app { LibraryActions(model: a).play(s.ids) } }
        tagB.action = { [weak self] in if let s = self { TagsUI.shared.openPalette(s.ids) } }
        tagB.tip(L("tag.selTagTip", en: "Add or remove tags on these tracks") + "  (⌘T)")
        add.action = { [weak self] in
            guard let s = self, let a = s.app else { return }
            let ids = s.ids
            SummitMenu.popUp(LibraryActions(model: a).addToPlaylistItems(ids), in: s.add)
        }
        clear.action = { [weak self] in self?.onClear() }
        clear.tip(L("clearSel") + "  (Esc)")
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(ids: [String], app: AppModel) {
        self.ids = ids; self.app = app
        count.set(LKText.label(L("nSelected", ["n": ids.count.formatted()]), 11, NSTokens.tube, tracking: 1.2))
    }
    override func layout() {
        super.layout()
        let w = bounds.width
        line.frame = NSRect(x: 0, y: 0, width: w, height: 1 / max(1, window?.backingScaleFactor ?? 2))
        let h: CGFloat = 38, y0: CGFloat = 1
        var r = w - 16
        for b in [clear, add, tagB, play] {
            let bw = b.width
            r -= bw
            b.frame = NSRect(x: r, y: y0 + (h - 22) / 2, width: bw, height: 22)
            r -= 12
        }
        count.place(in: NSRect(x: 16, y: y0, width: max(0, r - 16), height: h), font: RailText.label(11))
    }
    /// Esc clears (only while shown: a hidden bar isn't in the responder chain's way).
    override func cancelOperation(_ sender: Any?) { onClear() }
    override func performKeyEquivalent(with e: NSEvent) -> Bool {
        if !isHiddenOrVeiled, e.keyCode == 53, window?.firstResponder is NSTableView { onClear(); return true }
        return super.performKeyEquivalent(with: e)
    }
}
