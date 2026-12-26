import Foundation
import Observation

/// Short messages at the bottom of the window, optionally with an Undo (or other) action.
/// Shown by `ToastOverlay` (SummitUI). Errors from stores land here as plain sentences.
/// The newest message shows at once. One with a button, or an error, that it interrupted comes back afterwards for the
/// time it had left; an Undo doesn't come back after a newer Undo (the button undoes the latest change).
@MainActor @Observable
public final class ToastCenter {
    public struct Toast: Identifiable, Equatable {
        public let id = UUID()
        public var message: String
        public var actionTitle: String?
        public var isError: Bool
        /// The action's shortcut for its tooltip (⌘Z for Undo; nil for custom actions).
        public var shortcut: String? { actionTitle != nil && isUndo ? "⌘Z" : nil }
        var isUndo = false
        /// What it is about: a newer message on the same topic replaces it for good.
        var topic: String?
        /// Too much to lose to another message: a button, or an error.
        var matters: Bool { actionTitle != nil || isError }
        let action: (@MainActor () -> Void)?
        public static func == (a: Toast, b: Toast) -> Bool { a.id == b.id }
    }

    public private(set) var current: Toast?
    private var dismissTask: Task<Void, Never>?
    @ObservationIgnored private var endsAt = ContinuousClock.now
    /// Interrupted messages that come back, the last one first.
    @ObservationIgnored private(set) var waiting: [(toast: Toast, left: Duration)] = []

    public init() {}

    /// Show a message. `undo`: adds an "Undo" button that runs it.
    public func show(_ message: String, undo: (@MainActor () -> Void)? = nil, seconds: Double = 5, topic: String? = nil) {
        present(Toast(message: message, actionTitle: undo == nil ? nil : T("toast.undo", "Undo"), isError: false, isUndo: undo != nil, topic: topic, action: undo), seconds)
    }

    /// Show a message with a custom action button.
    public func show(_ message: String, action title: String, seconds: Double = 6, topic: String? = nil, _ run: @escaping @MainActor () -> Void) {
        present(Toast(message: message, actionTitle: title, isError: false, topic: topic, action: run), seconds)
    }

    /// An error, in plain language (SummitError.message when it is one).
    public func error(_ error: Error, prefix: String? = nil) {
        if (error as? SummitError) == .cancelled || error is CancellationError { return }
        let m = error.summitMessage
        present(Toast(message: prefix.map { "\($0): \(m)" } ?? m, actionTitle: nil, isError: true, action: nil), 8)
    }

    public func error(_ message: String) {
        present(Toast(message: message, actionTitle: nil, isError: true, action: nil), 8)
    }

    public func runAction() {
        let a = current?.action
        dismiss()
        a?()
    }

    public func dismiss() {
        dismissTask?.cancel()
        next()
    }

    /// The message on screen is done: the last one it interrupted comes back.
    private func next() {
        if waiting.isEmpty { current = nil } else {
            let w = waiting.removeFirst()
            put(w.toast, w.left)
        }
    }

    /// Every message shown, oldest first (last 50; UI tests and debugging).
    @ObservationIgnored public private(set) var history: [String] = []

    private func present(_ t: Toast, _ seconds: Double) {
        if let c = current, c.matters {
            let left = endsAt - .now
            if left > .milliseconds(500) { waiting.insert((c, max(left, .seconds(3))), at: 0) }
        }
        waiting.removeAll { w in
            (w.toast.isUndo && t.isUndo) || (t.topic != nil && w.toast.topic == t.topic)
                || (w.toast.isError && t.isError && w.toast.message == t.message)
        }
        if waiting.count > 3 { waiting.removeLast(waiting.count - 3) }
        history.append(t.message)
        if history.count > 50 { history.removeFirst() }
        put(t, .seconds(seconds))
    }

    private func put(_ t: Toast, _ time: Duration) {
        current = t
        endsAt = .now + time
        dismissTask?.cancel()
        let id = t.id
        dismissTask = Task { [weak self] in
            try? await Task.sleep(for: time)
            guard !Task.isCancelled, self?.current?.id == id else { return }
            self?.next()
        }
    }
}

/// Loading state for a store.
public enum LoadState: Equatable, Sendable {
    case idle, loading, loaded
    case failed(String)
    public var isLoaded: Bool { self == .loaded }
    public var errorMessage: String? { if case .failed(let m) = self { return m } else { return nil } }
}
