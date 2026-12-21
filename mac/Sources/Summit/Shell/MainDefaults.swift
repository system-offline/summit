import Foundation

/// [int] `UserDefaults.didChangeNotification` is posted on the thread that wrote the defaults, and any store may write
/// off the main thread (TreeModel's save did: a `queue: nil` observer with `MainActor.assumeIsolated` trapped,
/// "Trace/BPT trap: 5"). Observe through this: on the main thread the body runs at once (same timing as before),
/// from any other thread it hops to the main queue.
enum MainDefaults {
    static func observe(_ store: UserDefaults? = nil, _ body: @escaping @MainActor () -> Void) -> NSObjectProtocol {
        nonisolated(unsafe) let body = body
        return NotificationCenter.default.addObserver(forName: UserDefaults.didChangeNotification, object: store, queue: nil) { _ in
            if Thread.isMainThread { MainActor.assumeIsolated { body() } }
            else { DispatchQueue.main.async { MainActor.assumeIsolated { body() } } }
        }
    }
}
