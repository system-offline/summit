import Foundation
import ObjectiveC

/// [sw-bugs] Notification blocks that end with their owner. A block observer lives until its token is removed, even when
/// the object it watches is gone: one table's worth stayed for every list ever built.
public final class NoteObservers: @unchecked Sendable {
    private var tokens: [NSObjectProtocol] = []   // written while the owner is set up, read in deinit
    public init() {}
    public func on(_ name: Notification.Name, object: Any? = nil, queue: OperationQueue? = nil,
                   _ block: @escaping @Sendable (Notification) -> Void) {
        tokens.append(NotificationCenter.default.addObserver(forName: name, object: object, queue: queue, using: block))
    }
    /// The observers of an object that isn't ours to add a property to (an NSTableView): freed with it.
    public static func of(_ owner: AnyObject) -> NoteObservers {
        if let o = objc_getAssociatedObject(owner, &key) as? NoteObservers { return o }
        let o = NoteObservers()
        objc_setAssociatedObject(owner, &key, o, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return o
    }
    nonisolated(unsafe) private static var key = 0
    deinit { for t in tokens { NotificationCenter.default.removeObserver(t) } }
}
