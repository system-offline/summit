import Foundation
import Observation

/// Short messages at the bottom of the window, optionally with an Undo (or other) action.
/// Shown by `ToastOverlay` (SummitUI). Errors from stores land here as plain sentences.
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
        let action: (@MainActor () -> Void)?
        public static func == (a: Toast, b: Toast) -> Bool { a.id == b.id }
    }

    public private(set) var current: Toast?
    private var dismissTask: Task<Void, Never>?

    public init() {}

    /// Show a message. `undo`: adds an "Undo" button that runs it.
    public func show(_ message: String, undo: (@MainActor () -> Void)? = nil, seconds: Double = 5) {
        present(Toast(message: message, actionTitle: undo == nil ? nil : T("toast.undo", "Undo", "取り消す"), isError: false, isUndo: true, action: undo), seconds)
    }

    /// Show a message with a custom action button.
    public func show(_ message: String, action title: String, seconds: Double = 6, _ run: @escaping @MainActor () -> Void) {
        present(Toast(message: message, actionTitle: title, isError: false, action: run), seconds)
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
        current = nil
    }

    /// Every message shown, oldest first (last 50; UI tests and debugging).
    @ObservationIgnored public private(set) var history: [String] = []

    private func present(_ t: Toast, _ seconds: Double) {
        current = t
        history.append(t.message)
        if history.count > 50 { history.removeFirst() }
        dismissTask?.cancel()
        let id = t.id
        dismissTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            guard !Task.isCancelled, self?.current?.id == id else { return }
            self?.current = nil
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
