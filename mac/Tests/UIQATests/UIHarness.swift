import AppKit
import QuartzCore
import SwiftUI
import Testing
import SummitObjC
import SummitUI
@testable import Summit

/// Every UI QA suite runs inside this one serialized suite: they share the app's singletons (PerformModel, the frame
/// driver, UIAnchors), so they must never run in parallel with each other.
///
/// They run only with `SUMMIT_UIQA=1` (`scripts/uiqa.sh`), in a `swift test` of their own: they host the whole app on
/// the main thread and measure its CPU, so they must not share the process with the other suites (they would hold the
/// main queue for seconds at a time, set process-wide test env, and count the other suites' main-thread work).
@MainActor @Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["SUMMIT_UIQA"] == "1",
                                        "UI QA runs on its own: scripts/uiqa.sh (SUMMIT_UIQA=1 swift test --filter UIQA)"))
enum UIQA {}

/// [fuzzexit] Posting a synthetic event from a test body without ending the test process.
///
/// `NSApp.postEvent` wakes the main run loop with `CFRunLoopStop` (`-[NSEvent _postAtStart:]`). CFRunLoopStop stops
/// the innermost run of the main run loop. Under `swift test` that run is swift-testing's async main
/// (`swift_task_asyncMainDrainQueue` → `CFRunLoopRun`) whenever the test body posts directly, outside a pump: the stop
/// stays pending while the test keeps running in nested runs, and the next `await` that returns to the outer loop
/// lets `CFRunLoopRun` return, and the runtime calls `exit(0)` mid-test (UIFuzz's click outside the What's New window,
/// 2026-12-21). In the app the outer loop is `NSApp.run`, which keeps going, so this is harness-only.
/// AppKit also posts events itself while `nextEvent` dequeues (tracking areas' entered / exited), so draining the
/// queue from a test body has the same effect. `nested` runs a closure inside a nested run of the main run loop, so
/// such a stop ends that nested run and nothing else; `post` is `postEvent` inside it.
@MainActor
enum UIQAEvents {
    static func nested(_ body: @escaping () -> Void) {
        var done = false
        CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.defaultMode.rawValue) { body(); done = true }
        CFRunLoopWakeUp(CFRunLoopGetMain())
        while !done { _ = CFRunLoopRunInMode(.defaultMode, 0.01, true) }
    }

    static func post(_ e: NSEvent, atStart: Bool = false) {
        nested { NSApp.postEvent(e, atStart: atStart) }
    }

    /// Runs of the main run loop entered since `installOuterLoopGuard` (0: only swift-testing's outer loop runs).
    nonisolated(unsafe) static var depth = 0
    private static var guarded = false

    /// AppKit posts events on its own too: the tracking-area update (`-[_NSTrackingAreaAKManager
    /// _activeTrackingAreasNeedUpdate]`, a run-loop block) posts entered / exited events, and when that block runs in
    /// the outer loop (the test is awaiting) the stop ends `CFRunLoopRun` and the process. This routes every
    /// `-[NSEvent _postAtStart:]` made while only the outer loop runs through a nested run (`nested`).
    static func installOuterLoopGuard() {
        guard !guarded else { return }
        guarded = true
        let obs = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity([.entry, .exit]).rawValue, true, 0) { _, a in
            UIQAEvents.depth += a == .entry ? 1 : -1
            if UIQAEvents.holdWaits, UIQAEvents.depth <= 0 {
                UIQAEvents.holdWaits = false
                MainActor.assumeIsolated { UIQAEvents.holdOuterLoop() }
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), obs, .commonModes)
        let c: AnyClass = NSEvent.self
        let a = Selector(("_postAtStart:")), b = #selector(NSEvent.uiqa_postAtStart(_:))
        guard let m1 = class_getInstanceMethod(c, a), let m2 = class_getInstanceMethod(c, b) else {
            print("uiqa: no -[NSEvent _postAtStart:]: the outer-loop guard is off"); return
        }
        method_exchangeImplementations(m1, m2)
        holdOuterLoop()
    }

    /// The post guard covers one caller of `CFRunLoopStop`. With the screen unlocked, others can stop the outer loop
    /// too while a test awaits (window-server events), and `swift_task_asyncMainDrainQueue` then calls `exit(0)`.
    /// This block runs in the outer loop at the test's next await and keeps running the loop inside it, so a stop
    /// from anywhere only ends one turn. The main queue (main-actor jobs) is served by the inner runs; swift-testing
    /// ends the process itself with `exit` when the run is over.
    ///
    /// Only in the outer loop: the first test may pump before it really waits (`Task.yield()` doesn't return to the
    /// loop), and the block then ran inside that pump, which never came back (a run that hung with no output). Met in
    /// a nested run it is queued again when that run ends.
    private static func holdOuterLoop() {
        CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.defaultMode.rawValue) {
            guard depth <= 0 else { holdWaits = true; return }
            while true {
                if CFRunLoopRunInMode(.defaultMode, 3600, false) == .stopped { outerStops += 1 }
            }
        }
        CFRunLoopWakeUp(CFRunLoopGetMain())
    }
    nonisolated(unsafe) private static var holdWaits = false
    /// Stops the held outer loop has survived.
    nonisolated(unsafe) static var outerStops = 0
}

extension NSEvent {
    @objc func uiqa_postAtStart(_ atStart: Bool) {
        if Thread.isMainThread, UIQAEvents.depth <= 0 {
            MainActor.assumeIsolated { UIQAEvents.nested { self.uiqa_postAtStart(atStart) } }
        } else {
            uiqa_postAtStart(atStart)
        }
    }
}

/// Reusable UI-QA harness (see mac/TESTING.md, "UI QA harness").
///
/// Hosts any SwiftUI view in a real NSWindow at an exact content size, independent of the machine's displays (a
/// borderless window is never clamped to a screen's visible frame, so 2560×1440 really is 2560×1440 on a 14" laptop),
/// lets a test change state and re-layout, and reads element frames by their `.uiAnchor("id")` names (window
/// coordinates, top-left origin). It also counts hosting-view layout passes (SummitObjC's layout tracer) so a test can
/// say "this screen, idle, lays out at most N times a second".
///
/// ```swift
/// let h = UIHost(size: UIHost.fullScreen1512) { MyView() }
/// h.pump(0.3)
/// let before = h.frame("deck.0")
/// state.width = 600; h.pump(0.2)
/// #expect(h.frame("deck.0") == before)
/// ```
@MainActor
final class UIHost {
    /// Full-screen content sizes of the displays Summit is used on (points). The user's 14" MacBook Pro (3024×1964,
    /// default "looks like" 1512×982) gives 1512×945 below the notch in full screen; the other scalings and two
    /// external monitors follow.
    static let fullScreen1512 = CGSize(width: 1512, height: 945)
    static let fullScreenSizes: [CGSize] = [
        CGSize(width: 1512, height: 945),    // 14" MBP default (notch area excluded)
        CGSize(width: 1352, height: 841),    // 14" MBP "more space" off: 1352×878, minus the notch band
        CGSize(width: 1800, height: 1132),   // 14" MBP "more space": 1800×1169, minus the notch band
        CGSize(width: 1920, height: 1080),   // external 1080p (no notch)
        CGSize(width: 2560, height: 1440),   // external 1440p (no notch)
    ]

    /// [uifuzz] Put the (invisible, click-through) window at the top-left of the main display instead of far off screen:
    /// AppKit keeps popovers and menus on a screen, so a popup test needs the window where a full-screen window is.
    static var onScreen = false
    /// [wavesmooth] A truly visible window on the built-in display (above other windows, still click-through): only
    /// then does the compositor present its drawables on the display's real vsync, which a smoothness test needs.
    static var visible = false
    /// The built-in display (ProMotion on the user's 14" MacBook Pro); nil without one.
    static var builtInScreen: NSScreen? {
        NSScreen.screens.first { s in
            (s.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber).map { CGDisplayIsBuiltin($0.uint32Value) != 0 } ?? false
        }
    }
    static func origin(for s: CGSize) -> CGPoint {
        if visible, let d = builtInScreen?.frame { return CGPoint(x: d.minX, y: d.maxY - s.height) }
        guard onScreen, let d = NSScreen.screens.first?.frame else { return CGPoint(x: -30000, y: -30000) }
        return CGPoint(x: d.minX, y: d.maxY - s.height)
    }

    private static var launched = false
    /// [uistable] Hosts not closed yet (`UIQAState.reset()` closes them: a window left open keeps reporting anchors).
    private static var open: [UIHost] = []
    static func closeAll(except keep: UIHost? = nil) { for h in open where h !== keep { h.close() } }
    private var closed = false
    let window: NSWindow
    /// The window's content: the hosting view, or [akshell] the AppKit shell itself when the content is `RootView`
    /// (the app's window has no SwiftUI root: the shell is its content view, so the harness hosts it the same way).
    private(set) var host: NSView
    /// The SwiftUI hosting view the content was built in.
    let swiftHost: UICountingHost
    let size: CGSize

    init<V: View>(size: CGSize, @ViewBuilder _ content: () -> V) {
        UIAnchors.enabled = true
        UIAnchors.frames = [:]
        UIAnchors.owners = [:]
        UIAnchors.ideals = [:]
        SummitLayoutTraceInstall()
        if !Self.launched {
            Self.launched = true
            let app = NSApplication.shared
            app.setActivationPolicy(.accessory)   // no Dock icon, no menu bar takeover
            app.finishLaunching()
        }
        self.size = size
        // [zerolag] Visible: a borderless window that can be key (synthetic typing into its search fields).
        let w: NSWindow = Self.visible
            ? ZLKeyWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
            : NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
        w.isReleasedWhenClosed = false
        w.appearance = NSAppearance(named: .darkAqua)
        w.backgroundColor = NSTokens.bg
        w.alphaValue = Self.visible ? 1 : 0   // never visible (unless a smoothness test asks), never takes the user's clicks
        if Self.visible { w.level = .floating }
        w.ignoresMouseEvents = true
        let h = UICountingHost(rootView: AnyView(content()))
        h.sizingOptions = []                  // the window decides the size, not the content
        w.contentView = h
        w.setFrame(NSRect(origin: Self.origin(for: size), size: size), display: false)
        w.orderFrontRegardless()
        window = w
        host = h
        swiftHost = h
        Self.open.append(self)
        host.display()   // first render: realises the NSViewRepresentables (tables, waveforms, display-link hosts)
        swiftHost.layoutSubtreeIfNeeded()
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.001))   // the shell is built a turn later
        adoptShell()
        pump(0.05)
    }

    /// [akshell] RootView is the AppKit shell in a representable: make the shell the window's content, like the app.
    /// Hosted under a SwiftUI root instead, the regions' own hosting views made the root graph re-render (a whole-window
    /// layout the app never does).
    private func adoptShell() {
        guard let shell = Self.find(ShellView.self, in: swiftHost) else {
            if window.contentView !== swiftHost { window.contentView = swiftHost; host = swiftHost }
            return
        }
        shell.removeFromSuperview()
        shell.frame = NSRect(origin: .zero, size: window.contentLayoutRect.size)
        shell.autoresizingMask = [.width, .height]
        window.contentView = shell
        host = shell
    }

    /// Replace the content (as `swiftHost.rootView = …`), adopting the shell when it is RootView.
    func setRoot(_ v: AnyView) {
        if window.contentView !== swiftHost { window.contentView = swiftHost; host = swiftHost }
        swiftHost.rootView = v
        swiftHost.display()
        swiftHost.layoutSubtreeIfNeeded()
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.001))
        adoptShell()
    }

    static func find<T: NSView>(_ t: T.Type, in v: NSView) -> T? {
        if let x = v as? T { return x }
        for s in v.subviews { if let x = find(t, in: s) { return x } }
        return nil
    }

    /// The size the content really got (a test asserts it equals the requested size).
    var actualSize: CGSize { host.bounds.size }

    /// Resize the window's content (exact; no screen clamping).
    func resize(_ s: CGSize) {
        window.setFrame(NSRect(origin: Self.origin(for: s), size: s), display: false)
        pump(0.05)
    }

    /// Run the main run loop (SwiftUI updates, timers, frame drivers) for `seconds`, then force a layout.
    func pump(_ seconds: Double) {
        if host === swiftHost { adoptShell() }
        defer { UIAnchors.collectAppKit() }   // [appkit] AppKit anchors' frames, like SwiftUI's after layout
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            RunLoop.main.run(mode: .default, before: min(end, Date().addingTimeInterval(0.01)))
            window.displayIfNeeded()   // an off-screen window gets no display cycle of its own
        }
        host.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        CATransaction.flush()
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.001))
    }

    /// Frame of the element tagged `.uiAnchor(id)` (window coordinates, top-left origin); nil = not on screen.
    func frame(_ id: String) -> CGRect? { UIAnchors.collectAppKit(fits: false); return UIAnchors.frames[id] }

    /// Writes what the window shows to a PNG (2x), for before/after screenshots at exact full-screen sizes
    /// (`--snapshot` windows are clamped to the display). Layer-backed Metal views may come out blank.
    func savePNG(_ path: String) {
        let v: NSView = host
        guard let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return }
        v.cacheDisplay(in: v.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: path))
    }

    /// The ideal size of an element tagged `.uiFitAnchor(id)` (what it would take untruncated).
    func ideal(_ id: String) -> CGSize? { UIAnchors.ideals[id] }

    /// Elements tagged `.uiFitAnchor` (with `prefix`) that got less width than they want: truncated labels.
    func truncated(prefix: String, tolerance: CGFloat = 0.5) -> [String] {
        UIAnchors.ideals.compactMap { id, ideal in
            guard id.hasPrefix(prefix), let f = UIAnchors.frames[id], f.width > 0 else { return nil }
            return f.width + tolerance < ideal.width ? "\(id) \(Int(f.width))<\(Int(ideal.width.rounded(.up)))" : nil
        }.sorted()
    }

    /// All anchors whose id starts with `prefix`.
    func frames(prefix: String) -> [String: CGRect] { UIAnchors.collectAppKit(); return UIAnchors.frames.filter { $0.key.hasPrefix(prefix) } }

    /// Layout passes of this window's hosting view while `body` runs (the AppKit requests that caused them are in
    /// `layoutReport()`).
    func layoutPasses(_ body: () -> Void) -> Int {
        SummitLayoutTraceReset()
        let n0 = UICountingHost.layouts
        body()
        return UICountingHost.layouts - n0
    }

    /// Layout passes per second over `seconds` of idling.
    func layoutRate(over seconds: Double) -> Double {
        Double(layoutPasses { pump(seconds) }) / seconds
    }

    /// Main-thread CPU use (percent of one core) while pumping for `seconds`: everything the app does on the main
    /// thread (SwiftUI updates, layout, timers, frame sinks), whatever caused it. Thread CPU time, so other threads
    /// and other processes don't count.
    func mainThreadCPU(over seconds: Double) -> Double {
        func now() -> Double { var t = timespec(); clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t); return Double(t.tv_sec) + Double(t.tv_nsec) / 1e9 }
        let c0 = now(), w0 = CACurrentMediaTime()
        pump(seconds)
        return 100 * (now() - c0) / (CACurrentMediaTime() - w0)
    }

    /// Who asked for layout during the last measurement (for failure messages).
    func layoutReport() -> String {
        SummitLayoutTraceCounts().sorted { $0.value.intValue > $1.value.intValue }.prefix(10)
            .map { "\($0.value) \($0.key)" }.joined(separator: "\n")
            + (ProcessInfo.processInfo.environment["UIQA_STACKS"] != nil ? "\nSTACK:\n" + (SummitLayoutTraceStacks()[ProcessInfo.processInfo.environment["UIQA_STACKS"] ?? ""] ?? "-") : "")
    }

    /// Tear the view graph down (so a closed window's views stop reporting anchors) and close the window.
    func close() {
        guard !closed else { return }
        closed = true
        Self.open.removeAll { $0 === self }
        if window.contentView !== swiftHost { window.contentView = swiftHost; host = swiftHost }
        swiftHost.rootView = AnyView(EmptyView())
        pump(0.05)
        window.orderOut(nil)
        window.contentView = nil
        window.close()
        UIAnchors.frames = [:]
        UIAnchors.owners = [:]
        UIAnchors.ideals = [:]
    }
}

/// [zerolag] A borderless window that can become key.
final class ZLKeyWindow: NSWindow {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
}

/// The hosting view: counts its layout passes (a whole-window SwiftUI layout + render each).
final class UICountingHost: NSHostingView<AnyView> {
    nonisolated(unsafe) static var own = 0
    /// The window's layout passes plus the kept screens' own hosting views' ([fixedlayout] KeptScreensHost).
    static var layouts: Int { own + KeptHostingView.layouts }
    override func layout() {
        Self.own += 1
        KeptHostingView.inWindowLayout = true
        defer { KeptHostingView.inWindowLayout = false }
        super.layout()
    }
}

/// Geometry checks shared by layout tests.
enum UIGeometry {
    /// Pairs of frames that overlap by more than `tolerance` points in both directions.
    static func overlaps(_ frames: [String: CGRect], tolerance: CGFloat = 0.5) -> [(String, String)] {
        let items = frames.sorted { $0.key < $1.key }
        var out: [(String, String)] = []
        for i in items.indices {
            for j in items.indices where j > i {
                let r = items[i].value.intersection(items[j].value)
                if !r.isNull, r.width > tolerance, r.height > tolerance { out.append((items[i].key, items[j].key)) }
            }
        }
        return out
    }

    /// Frames not fully inside `bounds` (clipped / pushed off screen).
    static func outside(_ frames: [String: CGRect], bounds: CGRect, tolerance: CGFloat = 0.5) -> [String] {
        frames.filter { !bounds.insetBy(dx: -tolerance, dy: -tolerance).contains($0.value) }.map(\.key).sorted()
    }
}
