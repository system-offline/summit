import AppKit
import SummitObjC

/// [r32] A table whose every visible row changes at once (the tag panel narrows it, a sort reorders it) redraws them a
/// few per frame, top down: forty rows in one frame took 10-14 ms, more than a 120 Hz frame. Until its turn (about
/// 25 ms for a full screen) a row keeps the picture it had. A scroll meanwhile draws everything that is left.
@MainActor public final class RowStage: NSObject {
    /// On in the running app (`Prewarm.enabled`); off, rows draw at once, as snapshot tests expect.
    public static var live = false
    /// Wired by the app layer to `{ LiveActivityGate.shared.isActive }` so staging never starts mid-set (ADR-0014).
    public static var isLiveHeld: @MainActor () -> Bool = { false }
    /// Hard wall-clock deadline preventing WindowServer display-link pauses from pinning staged rows (ADR-0014).
    public static var maxHoldDuration: TimeInterval = 0.25
    /// Optional watchdog hooks wired by the app layer (`SummitUI` does not import `Summit`).
    public static var onLinkState: (@MainActor (Bool, UInt) -> Void)?
    public static var onLinkTick: (@MainActor (UInt) -> Void)?
    /// [r36] A control that changes a page: it answers in this frame, `work` runs in the next (at once when not live).
    /// Only the last of several quick picks runs.
    public final class Turn {
        private var serial = 0
        public private(set) var pending = false
        public init() {}
        @MainActor public func next(_ work: @escaping @MainActor () -> Void) {
            guard RowStage.live else { work(); return }
            serial += 1; pending = true
            let mine = serial
            SummitVeilActing(0.1)
            let t = Timer(timeInterval: 0.009, repeats: false) { _ in
                MainActor.assumeIsolated {
                    guard mine == self.serial else { return }
                    self.pending = false
                    work()
                }
            }
            RunLoop.main.add(t, forMode: .common)
        }
    }

    static let perFrame = 8
    static let minRows = 16

    private weak var table: NSTableView?
    private var held: [ObjectIdentifier: FastRowView] = [:]
    private var link: CADisplayLink?
    private var deadlineTimer: Timer?
    private var windowObservers: [NSObjectProtocol] = []
    private var top: CGFloat = 0
    private var ticks = 0
    private(set) var holding = false

    init(_ t: NSTableView) { table = t }

    /// [r33] Draws rows `from`..<`from + count` of a veiled list now; the next row, or nil after the last visible one.
    /// (A veiled list's redraws otherwise all wait for the frame that shows it.)
    public static func drawVeiled(_ table: NSTableView, from: Int, count: Int = 8) -> Int? {
        (table as? IceTableView)?.stage.finish()
        let vis = table.rows(in: table.visibleRect), start = max(from, vis.location), end = vis.location + vis.length
        guard start < end else { return nil }
        for r in start..<min(end, start + count) {
            guard let v = table.rowView(atRow: r, makeIfNecessary: true) else { continue }
            v.layoutSubtreeIfNeeded()
            SummitVeilDraw { v.layer?.setNeedsDisplay(); v.layer?.displayIfNeeded() }
            v.needsDisplay = false
        }
        return start + count < end ? start + count : nil
    }

    func begin() {
        guard Self.live, !Self.isLiveHeld(), !holding, let table, let w = table.window, w.occlusionState.contains(.visible),
              !table.isHiddenOrHasHiddenAncestor, !SummitVeilIsVeiled(table),
              table.rows(in: table.visibleRect).length >= Self.minRows else { return }
        holding = true
        ticks = 0
        top = table.visibleRect.minY
        table.needsLayout = true   // `IceTableView.layout` draws the first rows in this same frame
        let l = table.displayLink(target: self, selector: #selector(tick))
        l.add(to: .main, forMode: .common)
        link = l
        let dt = Timer(timeInterval: Self.maxHoldDuration, repeats: false) { [weak self] _ in   // ADR-0014
            MainActor.assumeIsolated { self?.finish() }
        }
        RunLoop.main.add(dt, forMode: .common)
        deadlineTimer = dt
        let nc = NotificationCenter.default
        let occ = nc.addObserver(forName: NSWindow.didChangeOcclusionStateNotification, object: w, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                guard let win = self.table?.window, win.occlusionState.contains(.visible) else {
                    self.finish()
                    return
                }
            }
        }
        let cls = nc.addObserver(forName: NSWindow.willCloseNotification, object: w, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.finish() }
        }
        windowObservers = [occ, cls]
        Self.onLinkState?(true, UInt(bitPattern: ObjectIdentifier(self)))
    }

    /// True: the row waits for its turn. Never a row with nothing drawn yet.
    func hold(_ v: FastRowView) -> Bool {
        guard holding, let table, v.superview === table, v.layer?.contents != nil else { return false }
        if abs(table.visibleRect.minY - top) > 0.5 { finish(); return false }
        held[ObjectIdentifier(v)] = v
        return true
    }

    func release(_ n: Int = RowStage.perFrame) {
        guard !held.isEmpty else { return }
        let next = held.values.sorted { $0.frame.minY < $1.frame.minY }.prefix(n)
        for v in next { held[ObjectIdentifier(v)] = nil; v.displayNow() }
    }

    func finish() {
        guard holding else { return }
        holding = false
        deadlineTimer?.invalidate(); deadlineTimer = nil
        let nc = NotificationCenter.default
        for o in windowObservers { nc.removeObserver(o) }
        windowObservers = []
        link?.invalidate(); link = nil
        Self.onLinkState?(false, UInt(bitPattern: ObjectIdentifier(self)))
        let left = held.values
        held = [:]
        left.forEach { $0.displayNow() }
    }

    @objc private func tick() {
        Self.onLinkTick?(UInt(bitPattern: ObjectIdentifier(self)))
        ticks += 1
        guard let table, let w = table.window, w.occlusionState.contains(.visible),
              !table.isHiddenOrHasHiddenAncestor, !SummitVeilIsVeiled(table), !Self.isLiveHeld(),
              abs(table.visibleRect.minY - top) <= 0.5 else {
            finish()
            return
        }
        release()
        if held.isEmpty, ticks >= 2 { finish() }
    }
}

/// [r32] Tooltip areas of rows that moved or resized, registered a few rows at a time once things are quiet: for forty
/// rows AppKit's tracking areas took a fifth of the frame. (A tooltip needs the pointer to rest far longer than this.)
@MainActor enum RowTips {
    private static var rows: [ObjectIdentifier: () -> FastRowView?] = [:]
    private static var timer: Timer?
    private static var quietFrom = 0.0
    static func queue(_ v: FastRowView) {
        guard RowStage.live else { v.refreshTips(); return }
        rows[ObjectIdentifier(v)] = { [weak v] in v }
        quietFrom = CACurrentMediaTime() + 0.3
        if timer == nil { schedule(0.3) }
    }
    private static func schedule(_ after: TimeInterval) {
        let t = Timer(timeInterval: after, repeats: false) { _ in MainActor.assumeIsolated { run() } }
        RunLoop.main.add(t, forMode: .default)
        timer = t
    }
    private static func run() {
        timer = nil
        let wait = quietFrom - CACurrentMediaTime()
        if wait > 0.005 { schedule(wait); return }   // more rows came meanwhile
        for k in rows.keys.prefix(6) { rows.removeValue(forKey: k)?()?.refreshTips() }
        if !rows.isEmpty { schedule(0.02) }
    }
}
