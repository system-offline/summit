import Foundation

/// [uifix] UI QA tests drive the app's process-wide singletons (PerformModel.shared, its frame driver, UIAnchors):
/// each runs its body through this gate, one at a time. [uistable] Every body starts from `UIQAState.reset()`.
@MainActor
enum SharedStateGate {
    private static var busy = false
    private static var waiters: [CheckedContinuation<Void, Never>] = []

    /// `keeping`: a suite's own long-lived window (IdleBudgetTests) that the reset leaves open, decks loaded.
    static func run<T>(keeping: UIHost? = nil, _ body: @MainActor () async throws -> T) async rethrows -> T {
        if busy { await withCheckedContinuation { waiters.append($0) } } else { busy = true }
        defer {
            if waiters.isEmpty { busy = false } else { waiters.removeFirst().resume() }
        }
        UIQAState.reset(keeping: keeping)
        return try await body()
    }
}
