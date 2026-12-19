import Foundation

/// [uifix] Tests only. Test targets run in parallel in one `swift test` process, and some tests drive the app's
/// process-wide singletons (PerformModel.shared, its frame driver, UIAnchors). Such tests run their body through this
/// gate, one at a time, so they don't step on each other (e.g. a hosted Perform screen re-attaching PerformModel's
/// library while a grid-editor test is asserting on it).
@MainActor
enum SharedStateGate {
    private static var busy = false
    private static var waiters: [CheckedContinuation<Void, Never>] = []

    static func run<T>(_ body: @MainActor () async throws -> T) async rethrows -> T {
        if busy { await withCheckedContinuation { waiters.append($0) } } else { busy = true }
        defer {
            if waiters.isEmpty { busy = false } else { waiters.removeFirst().resume() }
        }
        return try await body()
    }
}
