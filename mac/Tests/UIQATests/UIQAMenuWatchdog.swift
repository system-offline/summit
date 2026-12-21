import AppKit

/// [int] No UI QA test can hang in a menu: whenever a menu starts tracking (a modal loop: a real click on a pop-up,
/// a context menu, a test that opens one on purpose), a watchdog checks it every 0.25 s in every run-loop mode and
/// cancels the tracking once nothing has changed for `stall` (2 s): no submenu opened or closed, no highlight moved.
/// A menu walk that keeps moving (ZeroLagProofTests' visible walk) is never cut; a stuck one ends within 2 s.
/// Installed once per process by `UIQAEnv.setUp()`. `log` lists every menu it closed (ZeroLagProofTests fails on any);
/// `touch()` marks activity a menu script made (keys). One watchdog for every suite (aklower's ZLMenuWatchdog merged in).
@MainActor enum UIQAMenuWatchdog {
    static let stall: TimeInterval = 2.0
    private(set) static var cancelled = 0
    private(set) static var log: [String] = []
    /// Activity in the open menu that doesn't move its highlight (a script's key, a submenu about to open).
    static func touch() { lastChange = CACurrentMediaTime() }
    private static var installed = false
    private static var open: [NSMenu] = []
    private static var lastChange = 0.0
    private static var lastSignature = ""
    private static var timer: Timer?

    static func install() {
        guard !installed else { return }
        installed = true
        let nc = NotificationCenter.default
        nc.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { n in
            MainActor.assumeIsolated { began(n.object as? NSMenu) }
        }
        nc.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: nil) { n in
            MainActor.assumeIsolated { ended(n.object as? NSMenu) }
        }
    }

    private static func began(_ m: NSMenu?) {
        guard let m else { return }
        open.append(m)
        lastChange = CACurrentMediaTime()
        guard timer == nil else { return }
        let t = Timer(timeInterval: 0.1, repeats: true) { _ in MainActor.assumeIsolated { check() } }
        RunLoop.main.add(t, forMode: .common)
        RunLoop.main.add(t, forMode: .eventTracking)
        timer = t
    }
    private static func ended(_ m: NSMenu?) {
        open.removeAll { $0 === m }
        lastChange = CACurrentMediaTime()
        if open.isEmpty { timer?.invalidate(); timer = nil }
    }
    private static func check() {
        guard let root = open.first else { timer?.invalidate(); timer = nil; return }
        let sig = open.map { "\(ObjectIdentifier($0).hashValue):\($0.highlightedItem.map { $0.title } ?? "-")" }.joined(separator: "|")
        let now = CACurrentMediaTime()
        if sig != lastSignature { lastSignature = sig; lastChange = now; return }
        guard now - lastChange >= stall else { return }
        cancelled += 1
        let what = root.items.prefix(3).map(\.title).joined(separator: ", ")
        log.append(String(format: "menu [%@…] (%d items) still open with no activity for %.1f s: cancelled", what, root.items.count, now - lastChange))
        print("UIQAMenuWatchdog: " + log.last!)
        for m in open.reversed() { m.cancelTrackingWithoutAnimation() }
        open = []
        lastChange = now
        timer?.invalidate(); timer = nil
    }
}
