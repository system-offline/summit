import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// The A–Z artist list: an NSTableView (cell reuse, no per-row SwiftUI cost) so 1,900+ names open instantly and
/// scroll at full frame rate. Letter heading rows, track counts, sign-blue bar on the open artist; click opens,
/// arrow keys move, drag an artist onto a playlist to add all their songs, right-click to play / shuffle / add.
struct ArtistList: NSViewRepresentable {
    let artists: [LibraryStore.Artist]
    let openID: String?
    let revealToken: Int
    let onOpen: (LibraryStore.Artist) -> Void
    @Environment(AppModel.self) private var model

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSScrollView {
        context.coordinator.model = model
        context.coordinator.parent = self
        return Self.makeScroll(context.coordinator)
    }

    /// [aklib] The scroll view + table for a coordinator (SwiftUI wrapper and the AppKit Artists pane share it).
    static func makeScroll(_ coordinator: Coordinator) -> NSScrollView {
        let t = ArtistTableView()
        t.headerView = nil
        t.style = .plain
        t.rowHeight = 24
        t.intercellSpacing = .zero
        t.backgroundColor = NSTokens.bg
        t.focusRingType = .none
        t.selectionHighlightStyle = .none
        t.allowsEmptySelection = true
        t.appearance = NSAppearance(named: .darkAqua)
        let col = NSTableColumn(identifier: .init("a"))
        col.resizingMask = .autoresizingMask
        t.addTableColumn(col)
        t.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        t.dataSource = coordinator
        t.delegate = coordinator
        t.setDraggingSourceOperationMask(.copy, forLocal: true)
        t.setDraggingSourceOperationMask(.copy, forLocal: false)
        let m = NSMenu(); m.delegate = coordinator; t.menu = m
        t.toolTip = Strings.libArtistDragTip
        let scroll = NSScrollView()
        scroll.documentView = t
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.drawsBackground = true
        scroll.backgroundColor = NSTokens.bg
        scroll.appearance = NSAppearance(named: .darkAqua)
        coordinator.table = t
        if let p = coordinator.parent { coordinator.update(p) }
        return scroll
    }

    func updateNSView(_ v: NSScrollView, context: Context) { context.coordinator.model = model; context.coordinator.update(self) }

    /// [aklib] Built outside SwiftUI (no environment): the model comes from the coordinator.
    init(artists: [LibraryStore.Artist], openID: String?, revealToken: Int, onOpen: @escaping (LibraryStore.Artist) -> Void) {
        self.artists = artists; self.openID = openID; self.revealToken = revealToken; self.onOpen = onOpen
    }

    enum Row { case letter(String); case artist(LibraryStore.Artist) }

    @MainActor final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSMenuDelegate {
        var parent: ArtistList?
        /// [aklib] The app (the SwiftUI wrapper sets it from its environment; AppKit owners directly).
        weak var model: AppModel?
        weak var table: NSTableView?
        var rows: [Row] = []
        var rowOf: [String: Int] = [:]
        var lastIDs: [String] = []
        var lastBase: UnsafeRawPointer?
        var lastCount = -1
        var lastOpen: String?
        var lastReveal = -1
        var settingSelection = false

        func update(_ p: ArtistList) {
            parent = p
            guard let table else { return }
            // Same array buffer as last time (the unfiltered list, every tab switch): nothing to compare.
            let base = p.artists.withUnsafeBufferPointer { UnsafeRawPointer($0.baseAddress) }
            let same = base != nil && base == lastBase && p.artists.count == lastCount
            lastBase = base; lastCount = p.artists.count
            if !same && p.artists.count >= Self.backgroundRows {
                // [perf100k] A big artist list (100k tracks ≈ 8,000 artists) is compared and indexed off the main
                // thread; the current rows stay up until it lands (a newer list drops an older one).
                generation &+= 1
                let gen = generation, artists = p.artists, last = lastIDs
                Task { @MainActor [weak self] in
                    let built = await Task.detached(priority: .userInitiated) { Self.build(artists, unless: last) }.value
                    guard let self, self.generation == gen, let built else { return }
                    self.install(built)
                    if let p = self.parent { self.update(p) }   // open / reveal against the new rows
                }
            } else if !same, let built = Self.build(p.artists, unless: lastIDs) {
                generation &+= 1
                install(built)
            }
            if p.openID != lastOpen {
                let old = lastOpen.flatMap { rowOf[$0] }, new = p.openID.flatMap { rowOf[$0] }
                let first = lastOpen == nil
                lastOpen = p.openID
                let changed = IndexSet([old, new].compactMap { $0 })
                if !changed.isEmpty { table.reloadData(forRowIndexes: changed, columnIndexes: [0]) }
                settingSelection = true
                table.selectRowIndexes(new.map { IndexSet(integer: $0) } ?? [], byExtendingSelection: false)
                settingSelection = false
                if first, let new { center(new) }
            }
            if p.revealToken != lastReveal {
                lastReveal = p.revealToken
                if let r = p.openID.flatMap({ rowOf[$0] }) { center(r) }
            }
        }

        /// Scroll so the row sits in the middle (after layout, so it also works on first appearance).
        func center(_ row: Int) {
            DispatchQueue.main.async { [weak self] in
                guard let t = self?.table, let clip = t.enclosingScrollView?.contentView, row < t.numberOfRows else { return }
                let r = t.rect(ofRow: row)
                let y = max(0, min(r.midY - clip.bounds.height / 2, t.bounds.height - clip.bounds.height))
                clip.scroll(to: NSPoint(x: 0, y: y))
                t.enclosingScrollView?.reflectScrolledClipView(clip)
            }
        }

        /// Lists this long are built off the main thread.
        static let backgroundRows = 2_000
        var generation = 0
        struct Built: Sendable { var ids: [String]; var rows: [Row]; var rowOf: [String: Int] }
        /// The rows for a list, nil when its ids are `unless` (nothing changed).
        nonisolated static func build(_ artists: [LibraryStore.Artist], unless last: [String]) -> Built? {
            let ids = artists.map(\.id)
            if ids == last { return nil }
            var rows: [Row] = [], rowOf: [String: Int] = [:]
            rows.reserveCapacity(ids.count + 30); rowOf.reserveCapacity(ids.count)
            var letter = ""
            for a in artists {
                if a.letter != letter { letter = a.letter; rows.append(.letter(letter)) }
                rowOf[a.id] = rows.count
                rows.append(.artist(a))
            }
            return Built(ids: ids, rows: rows, rowOf: rowOf)
        }
        func install(_ b: Built) {
            lastIDs = b.ids; rows = b.rows; rowOf = b.rowOf
            table?.reloadData()
            lastOpen = nil
        }

        func artist(at row: Int) -> LibraryStore.Artist? {
            guard rows.indices.contains(row), case let .artist(a) = rows[row] else { return nil }
            return a
        }

        func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

        func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
            if case .letter = rows[row] { return row == 0 ? 26 : 34 }
            return 24
        }

        func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool { artist(at: row) != nil }

        func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
            switch rows[row] {
            case let .letter(l):
                let id = NSUserInterfaceItemIdentifier("letter")
                let v = (tableView.makeView(withIdentifier: id, owner: nil) as? LetterCell) ?? LetterCell(id)
                if v.label.stringValue != l { v.label.stringValue = l; v.place() }
                return v
            case let .artist(a):
                let id = NSUserInterfaceItemIdentifier("artist")
                let v = (tableView.makeView(withIdentifier: id, owner: nil) as? ArtistCell) ?? ArtistCell(id)
                v.set(a.name, count: a.tracks.count, on: a.id == parent?.openID)
                return v
            }
        }

        func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
            let v = ArtistRowView()
            v.on = artist(at: row).map { $0.id == parent?.openID } ?? false
            return v
        }

        func tableViewSelectionDidChange(_ n: Notification) {
            guard !settingSelection, let t = table, let a = artist(at: t.selectedRow) else { return }
            if a.id != parent?.openID { parent?.onOpen(a) }
        }

        // drag: all the artist's songs
        func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
            guard let a = artist(at: row), let lib = model?.library else { return nil }
            let ts = lib.tracks(indices: a.tracks)
            return TrackDrag.pasteboardItem(ids: ts.map(\.id), titles: ts.map { "\($0.artist) – \($0.title)" }.joined(separator: "\n"))
        }

        // right-click
        func menuNeedsUpdate(_ menu: NSMenu) {
            menu.removeAllItems()
            guard let t = table, let a = artist(at: t.clickedRow), let model else { return }
            let ids = model.library.tracks(indices: a.tracks).map(\.id)
            let actions = LibraryActions(model: model)
            let items: [TrackMenuItem] = [
                .action(a.name, enabled: false) {},
                .divider,
                .action(L("ctx.play"), symbol: "play.fill") { actions.play(ids, label: a.name) },
                .action(L("shuffleBtn"), symbol: "shuffle") { actions.shuffle(ids, label: a.name) },
                .action(Strings.libPlayNext, symbol: "text.line.first.and.arrowtriangle.forward") { model.player.playNext(ids) },
                .divider,
                model.addToPlaylistSubmenu(ids),
            ]
            for i in items { menu.addItem(Self.nsItem(i)) }
        }

        static func nsItem(_ item: TrackMenuItem) -> NSMenuItem { TrackMenuItem.nsMenuItem(item) }   // [menus] lazy submenus, cached symbols
    }
}

private final class ArtistTableView: NSTableView {
    // [aklib] No drawBackground override: backgroundColor (NSTokens.bg) is the layer colour (no CPU raster per scrolled strip).
    override var acceptsFirstResponder: Bool { true }
}

private final class ArtistRowView: NSTableRowView {
    var on = false
    override func drawBackground(in dirtyRect: NSRect) {
        NSTokens.bg.setFill(); bounds.fill()
        if on {
            NSTokens.sign.withAlphaComponent(0.16).setFill(); bounds.fill()
            NSTokens.sign.setFill(); NSRect(x: 0, y: 0, width: 2, height: bounds.height).fill()
        }
    }
    override func drawSelection(in dirtyRect: NSRect) { drawBackground(in: dirtyRect) }
}

/// [akshell] Frames, no constraints: anchors put both labels (and their content-size constraints) in the window's
/// Auto Layout engine, so every row made or re-used on a scroll / reload was solved there. Same geometry as the
/// constraints: alignment rects of one text line, vertically centred; the count 12 pt from the right edge at its text
/// width, the name from 12 pt in up to 6 pt before the count (it truncates there, as the low compression resistance did).
private final class ArtistCell: NSTableCellView {
    let name = FastLabel(labelWithString: "")
    let count = NSTextField(labelWithString: "")
    private var countWidth: CGFloat = 0
    init(_ id: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        identifier = id
        name.font = Typo.nsBody(12.5); name.lineBreakMode = .byTruncatingTail
        count.font = Typo.nsMono(10.5); count.alignment = .right
        addSubview(name); addSubview(count)
    }
    required init?(coder: NSCoder) { fatalError() }
    func set(_ n: String, count c: Int, on: Bool) {
        if name.stringValue != n { name.stringValue = n }
        name.textColor = on ? NSTokens.hi : NSTokens.text
        let cs = String(c)
        if count.stringValue != cs || countWidth == 0 {
            count.stringValue = cs
            countWidth = count.intrinsicContentSize.width
            place()   // a re-used cell keeps its size: no layout pass would come
        }
        count.textColor = on ? NSTokens.tube : NSTokens.faint
    }
    override func layout() { super.layout(); place() }
    override func resizeSubviews(withOldSize oldSize: NSSize) { place() }
    private func place() {
        let b = bounds
        let ch = FastLabel.lineHeight(count.font!), nh = FastLabel.lineHeight(name.font!)
        let ca = NSRect(x: b.maxX - 12 - countWidth, y: b.midY - ch / 2, width: countWidth, height: ch)
        let na = NSRect(x: b.minX + 12, y: b.midY - nh / 2, width: max(0, ca.minX - 6 - (b.minX + 12)), height: nh)
        let cf = count.frame(forAlignmentRect: ca), nf = name.frame(forAlignmentRect: na)
        if count.frame != cf { count.frame = cf }
        if name.frame != nf { name.frame = nf }
    }
}

private final class LetterCell: NSTableCellView {
    let label = NSTextField(labelWithString: "")
    init(_ id: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        identifier = id
        label.font = Typo.nsLabel(10)
        label.textColor = NSTokens.sign
        addSubview(label)
    }
    override func layout() { super.layout(); place() }
    override func resizeSubviews(withOldSize oldSize: NSSize) { place() }
    func place() {   // [akshell] frames: 12 pt in, 5 pt above the bottom edge (was constraints)
        let s = label.intrinsicContentSize
        let r = label.frame(forAlignmentRect: NSRect(x: 12, y: isFlipped ? bounds.height - 5 - s.height : 5, width: s.width, height: s.height))
        if label.frame != r { label.frame = r }
    }
    required init?(coder: NSCoder) { fatalError() }
    override func draw(_ dirtyRect: NSRect) {
        NSTokens.lineSoft.setFill()
        NSRect(x: 0, y: 0, width: bounds.width, height: 1).fill()
    }
}
