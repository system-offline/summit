import AppKit
import SummitKit
import SwiftUI

// MARK: - [aklib] TrackTable without SwiftUI

/// Everything a track table shows and does, as plain values and closures (no SwiftUI bindings, no view context).
/// Build a `TrackTableController` from it, then call `update(_:)` with a new spec whenever the source changes.
public struct TrackTableSpec {
    public var tracks: [Track]
    public var columns: [TrackColumn]
    public var selection: Set<String>
    public var sort: TrackSort?
    public var playingID: String?
    public var revealID: String?
    public var autosaveName: String?
    /// The user changed the selection (click, keys, menu-click). The controller already keeps it; mirror it if needed.
    public var onSelect: ((Set<String>) -> Void)?
    /// The user clicked a header. The controller re-sorts by itself; persist / mirror it here.
    public var onSort: ((TrackSort?) -> Void)?
    public var onActivate: ((Track, [Track]) -> Void)?
    public var onToggleLike: ((Track) -> Void)?
    public var onDelete: ((Set<String>) -> Void)?
    public var menu: (([String]) -> [TrackMenuItem])?
    public var onReorder: ((IndexSet, Int) -> Void)?
    public var onDropIDs: (([String], Int) -> Void)?

    public init(tracks: [Track] = [], columns: [TrackColumn] = [.liked, .title, .artist, .album, .bpm, .key, .time],
                selection: Set<String> = [], sort: TrackSort? = nil, playingID: String? = nil, revealID: String? = nil,
                autosaveName: String? = nil, onSelect: ((Set<String>) -> Void)? = nil, onSort: ((TrackSort?) -> Void)? = nil,
                onActivate: ((Track, [Track]) -> Void)? = nil, onToggleLike: ((Track) -> Void)? = nil,
                onDelete: ((Set<String>) -> Void)? = nil, menu: (([String]) -> [TrackMenuItem])? = nil,
                onReorder: ((IndexSet, Int) -> Void)? = nil, onDropIDs: (([String], Int) -> Void)? = nil) {
        self.tracks = tracks; self.columns = columns; self.selection = selection; self.sort = sort
        self.playingID = playingID; self.revealID = revealID; self.autosaveName = autosaveName
        self.onSelect = onSelect; self.onSort = onSort; self.onActivate = onActivate; self.onToggleLike = onToggleLike
        self.onDelete = onDelete; self.menu = menu; self.onReorder = onReorder; self.onDropIDs = onDropIDs
    }
}

/// [aklib] A TrackTable for AppKit screens: `view` (an NSScrollView holding the NSTableView) goes straight into a plain
/// AppKit view tree. Same table, cells, menus, drag & drop and diff reloads as the SwiftUI `TrackTable` (it drives the
/// same coordinator), but nothing here goes through SwiftUI: an update is a direct call.
@MainActor public final class TrackTableController {
    /// The scroll view to add to your view tree.
    public let view: NSScrollView
    public var tableView: NSTableView { view.documentView as! NSTableView }
    /// The rows / ids on screen (tests, tools).
    public var rows: TrackRowsProviding { coordinator }
    public var displayedTracks: [Track] { coordinator.rows }
    public private(set) var spec: TrackTableSpec
    private let coordinator: TrackTable.Coordinator
    private let box: Box

    /// What the bindings read and write: the controller's current selection and sort.
    private final class Box {
        var selection: Set<String> = []
        var sort: TrackSort?
        var onSelect: ((Set<String>) -> Void)?
        var onSort: ((TrackSort?) -> Void)?
    }

    public init(_ spec: TrackTableSpec) {
        self.spec = spec
        box = Box()
        coordinator = TrackTable.Coordinator(Self.table(spec, box))
        coordinator.appKitHosted = true
        view = TrackTable.makeScroll(coordinator, columns: spec.columns, autosaveName: spec.autosaveName)
    }

    /// Show a new spec: changed rows / sort reload (diffed), a new playing id redraws two rows, selection and reveal
    /// are applied. Columns and autosave name are fixed at init.
    public func update(_ spec: TrackTableSpec) {
        self.spec = spec
        coordinator.update(Self.table(spec, box), force: false)
    }

    /// Change one thing without rebuilding the spec by hand.
    public func update(_ change: (inout TrackTableSpec) -> Void) {
        var s = spec
        change(&s)
        update(s)
    }

    /// The selection as the table has it right now.
    public var selection: Set<String> { box.selection }
    public var sort: TrackSort? { box.sort }

    private static func table(_ spec: TrackTableSpec, _ box: Box) -> TrackTable {
        box.selection = spec.selection
        box.sort = spec.sort
        box.onSelect = spec.onSelect
        box.onSort = spec.onSort
        let sel = Binding<Set<String>>(get: { box.selection }, set: { box.selection = $0; box.onSelect?($0) })
        let sort = Binding<TrackSort?>(get: { box.sort }, set: { box.sort = $0; box.onSort?($0) })
        return TrackTable(tracks: spec.tracks, columns: spec.columns, selection: sel, sort: sort, playingID: spec.playingID,
                          revealID: spec.revealID, autosaveName: spec.autosaveName, onActivate: spec.onActivate,
                          onToggleLike: spec.onToggleLike, onDelete: spec.onDelete, menu: spec.menu,
                          onReorder: spec.onReorder, onDropIDs: spec.onDropIDs)
    }
}

// MARK: - [aklib] Cells made before they are needed

/// Row and cell views made at idle time after launch, so the first visit to a track list and the first scroll past
/// its initial rows don't create views on the frame path. Tables take from here when AppKit has no reusable view.
@MainActor public enum TrackCellPool {
    private static var texts: [TextCell] = []
    private static var nums: [TextCell] = []
    private static var likes: [LikeCell] = []
    private static var rowViews: [IceRowView] = []
    /// Made by the pool so far (tests).
    public static private(set) var made = 0
    /// Taken from the pool / made on demand because it was empty (tests: the frame path should only take).
    public static private(set) var taken = 0
    public static private(set) var missed = 0
    public static var available: Int { texts.count + nums.count + likes.count + rowViews.count }

    static func text(numeric: Bool) -> TextCell {
        if numeric, let c = nums.popLast() { taken += 1; return c }
        if !numeric, let c = texts.popLast() { taken += 1; return c }
        missed += 1
        return TextCell(identifier: .init(numeric ? "num" : "text"), numeric: numeric)
    }
    static func like() -> LikeCell {
        if let c = likes.popLast() { taken += 1; return c }
        missed += 1
        return LikeCell(identifier: .init("like"))
    }
    static func row() -> IceRowView {
        if let r = rowViews.popLast() { taken += 1; return r }
        missed += 1
        let r = IceRowView(); r.identifier = .init("row"); return r
    }

    private static var warming = false
    private static var wantRows = 128
    /// Fill the pool for `tables` lists of `rows` visible rows each. The app runs `prewarmStep` from its idle scheduler
    /// ([int] Prewarm, Summit); this standalone form (a few rows per run-loop turn) is kept for hosts without it.
    public static func prewarm(rows: Int = 64, tables: Int = 2, after: TimeInterval = 1.5) {
        guard !warming else { return }
        wantRows = rows * tables
        func step() { if prewarmStep() { DispatchQueue.main.asyncAfter(deadline: .now() + 0.02) { step() } } }
        DispatchQueue.main.asyncAfter(deadline: .now() + after) { step() }
    }
    /// One idle step (8 rows, well under a millisecond): true while the pool wants more.
    /// [aklib] Rows draw their own text (FastRowView): per row a row view and a heart; text cells only for the marked
    /// titles (playing / lights / stems / pair), a few.
    public static func prewarmStep(rows: Int? = nil) -> Bool {
        if let rows { wantRows = rows }
        if !warming {
            warming = true
            _ = FastLabel.lineHeight(TextCell.bodyFont); _ = FastLabel.lineHeight(TextCell.monoFont)
            _ = LikeCell.on; _ = LikeCell.off; _ = TextCell.date
        }
        for _ in 0..<8 {
            guard rowViews.count < wantRows else { warming = false; return false }
            let r = IceRowView(); r.identifier = .init("row"); rowViews.append(r)
            if texts.count < 24 { texts.append(TextCell(identifier: .init("text"), numeric: false)) }
            likes.append(LikeCell(identifier: .init("like")))
            made += 2
        }
        return true
    }

    /// Tests: empty the pool.
    public static func drain() { texts = []; nums = []; likes = []; rowViews = []; taken = 0; missed = 0; warming = false }
}
