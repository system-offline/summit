import Foundation

/// The app's undo manager. It knows on which screen each step was made, so ⌘Z during a mix can't take back something
/// done elsewhere, and a message's Undo button takes back what the message is about, not whatever came later.
public final class SummitUndoManager: UndoManager, @unchecked Sendable {
    /// A step: the screen it was made on (nil: not known) and when it was last made, undone or redone.
    public struct Mark: Sendable { public var origin: String?; public var stamp: UInt64 }

    /// The screen in use now.
    public var origin: () -> String? = { nil }
    /// ⌘Z / ⇧⌘Z ask first: (the step's name, its screen, redo) → go on?
    public var allow: (String, String?, Bool) -> Bool = { _, _, _ in true }
    /// ⌘Z / ⇧⌘Z did it: (the step's name, redo).
    public var did: (String, Bool) -> Void = { _, _ in }

    /// The step touched last.
    public private(set) var latest: Mark?
    private var undoMarks: [Mark] = [], redoMarks: [Mark] = []
    private var direct = false
    private var observer: NSObjectProtocol?
    nonisolated(unsafe) private static var clock: UInt64 = 0

    public override init() {
        super.init()
        levelsOfUndo = 30
        observer = NotificationCenter.default.addObserver(forName: .NSUndoManagerDidOpenUndoGroup, object: self, queue: nil) { [weak self] _ in
            guard let self, self.groupingLevel == 1, !self.isUndoing, !self.isRedoing else { return }
            self.redoMarks = []
            self.touch(Mark(origin: self.origin(), stamp: 0), to: \.undoMarks)
        }
    }
    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }

    private func touch(_ m: Mark, to stack: ReferenceWritableKeyPath<SummitUndoManager, [Mark]>) {
        Self.clock += 1
        let m = Mark(origin: m.origin, stamp: Self.clock)
        self[keyPath: stack].append(m)
        if levelsOfUndo > 0, self[keyPath: stack].count > levelsOfUndo {
            let overflow = self[keyPath: stack].count - levelsOfUndo
            self[keyPath: stack].removeFirst(overflow)
        }
        latest = m
    }

    public override func undo() {
        guard canUndo else { return }
        let name = undoActionName, asked = !direct
        if asked, !allow(name, undoMarks.last?.origin, false) { return }
        super.undo()
        touch(undoMarks.popLast() ?? Mark(origin: nil, stamp: 0), to: \.redoMarks)
        if asked { did(name, false) }
    }

    public override func redo() {
        guard canRedo else { return }
        let name = redoActionName, asked = !direct
        if asked, !allow(name, redoMarks.last?.origin, true) { return }
        super.redo()
        touch(redoMarks.popLast() ?? Mark(origin: nil, stamp: 0), to: \.undoMarks)
        if asked { did(name, true) }
    }

    /// Undo (or redo) without asking: a button that says what it does.
    public func undoNow(redo again: Bool = false) {
        direct = true
        defer { direct = false }
        again ? redo() : undo()
    }

    /// How many steps go away isn't known: the ones left count as made elsewhere.
    public override func removeAllActions() { super.removeAllActions(); forget() }
    public override func removeAllActions(withTarget target: Any) { super.removeAllActions(withTarget: target); forget() }
    private func forget() { undoMarks = []; redoMarks = []; latest = nil }
}

extension UndoManager {
    /// For a message's Undo button, taken right after the step was registered: undoes that step while it is still the
    /// newest one. False: something else was changed since, and nothing was undone.
    public func undoOfLatest() -> () -> Bool {
        guard let m = self as? SummitUndoManager else { return { [weak self] in self?.undo(); return true } }
        let stamp = m.latest?.stamp
        return { [weak m] in
            guard let m, m.latest?.stamp == stamp, m.canUndo else { return false }
            m.undoNow()
            return true
        }
    }
}

extension ToastCenter {
    /// A message whose Undo takes back the step just registered with `um`.
    public func show(_ message: String, undoing um: UndoManager?, seconds: Double = 5) {
        guard let um else { show(message, seconds: seconds); return }
        let undo = um.undoOfLatest()
        show(message, undo: { [weak self] in
            if !undo() { self?.show(T("toast.undoStale", "Not undone: something else was changed since. ⌘Z takes the changes back one by one.")) }
        }, seconds: seconds)
    }
}
