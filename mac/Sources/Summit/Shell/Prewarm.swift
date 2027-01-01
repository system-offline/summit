import AppKit
import SummitObjC
import QuartzCore

/// [int] THE one scheduler for work done ahead of time (building screens before their first visit, warming caches).
/// Replaces the per-owner schedulers (aklight's ShellView.schedulePrewarm, akshell's Container.prebuild, aklib's
/// prebuildNextAppKit, aksearch's 2 s factory loop, akplaylists' runPrewarmers) with two phases:
///
/// 1. **Launch** (`atLaunch`): before the first window, in registration order, until `launchBudgetMs` (250 ms) is spent;
///    what doesn't fit runs later as an idle step.
/// 2. **Idle** (`idle`): steps run on the main run loop, ONE step per run-loop turn, only when the next frame is more
///    than `frameMarginMs` (4 ms) away (display link of the shell's window; a timer stands in where a window gets no
///    display link, e.g. hidden UI QA windows). Default run-loop mode only: nothing runs while a menu, slider or drag
///    is tracking. Each step should take ≤ 4 ms; longer ones are recorded in `overruns` (owners: split them).
///
/// No step runs within `inputQuiet` (0.5 s) of a user input event (keys, mouse buttons, drags, scroll and its momentum)
/// or while a mouse button is held.
///
/// Owners: `Prewarm.idle("name") { …; return moreToDo }` from anywhere (a step returning true runs again later);
/// `Prewarm.next { … }` for the next piece of a build already started (runs before other queued steps).
/// Screens built hidden ahead of time: list them in `ShellScreens.ahead` (AppKit) or `KeepAlive` (SwiftUI); the shell
/// queues one step per screen.
///
/// Off: `SUMMIT_NO_PREWARM=1` (or the old `SUMMIT_NO_PREBUILD=1`); in UI QA off unless a test sets `enabled`.
@MainActor enum Prewarm {
    typealias Step = @MainActor () -> Bool

    static var enabled: Bool = {
        let env = ProcessInfo.processInfo.environment
        return env["SUMMIT_NO_PREWARM"] == nil && env["SUMMIT_NO_PREBUILD"] == nil && env["SUMMIT_UIQA"] == nil
    }() { didSet { if enabled { kick() } } }

    static let launchBudgetMs = 250.0
    static let frameMarginMs = 4.0
    static let stepBudgetMs = 4.0
    private static let logDrain = ProcessInfo.processInfo.environment["SUMMIT_LAUNCH_LOG"] != nil
    /// Idle steps start this long after the shell's window first appears.
    static var startDelay: TimeInterval = 0.5
    /// [int] No step within this long after a user input event (keys, clicks, drags, scroll incl. momentum): a step
    /// must never land in the frame that answers an input.
    static var inputQuiet: TimeInterval = 0.5
    private static var lastInput = 0.0
    private static var inputMonitor: Any?
    private static func watchInput() {
        guard inputMonitor == nil else { return }
        let mask: NSEvent.EventTypeMask = [.keyDown, .keyUp, .flagsChanged, .leftMouseDown, .leftMouseUp, .leftMouseDragged,
                                           .rightMouseDown, .rightMouseUp, .rightMouseDragged, .otherMouseDown, .otherMouseUp,
                                           .otherMouseDragged, .scrollWheel, .magnify, .swipe, .gesture]
        inputMonitor = NSEvent.addLocalMonitorForEvents(matching: mask) { e in
            MainActor.assumeIsolated { lastInput = CACurrentMediaTime() }   // scroll momentum events land here too
            return e
        }
    }
    /// Steps deferred by recent input (diagnostics).
    static private(set) var deferredByInput = 0

    /// Diagnostics: (name, ms) of every launch warm-up and idle step run; `overruns` = idle steps over `stepBudgetMs`.
    static private(set) var log: [(String, Double)] = []
    static private(set) var overruns: [(String, Double)] = []
    static private(set) var launchMs = 0.0

    /// [trims2] Launch-time main-thread work that runs outside the queue (a view's own first refresh in its window):
    /// recorded like an idle step, so launch-gate's worst-step / over-budget line counts it and a regression shows.
    static func record(_ name: String, _ ms: Double) {
        guard enabled else { return }
        log.append((name, ms))
        if ms > stepBudgetMs { overruns.append((name, ms)) }
        if logDrain { FileHandle.standardError.write(Data(String(format: "[prewarm] recorded %@ %.1f ms\n", name, ms).utf8)) }
    }

    /// [warmups] SUMMIT_LAUNCH_LOG only: main-thread blocks queued outside the scheduler (`onMainLoop`,
    /// `ShellRunLoop.next/after`, `Prewarm.timed`) in the first `traceSeconds` after the launch warm-ups are timed, and
    /// those over `traceMinMs` go into the log like a recorded step (launch-gate counts them). Off otherwise (no cost).
    nonisolated static let traceLaunch = ProcessInfo.processInfo.environment["SUMMIT_LAUNCH_LOG"] != nil
    static let traceSeconds = 12.0, traceMinMs = 1.0
    private static var traceFrom: Double?
    /// Runs `body`, timed under SUMMIT_LAUNCH_LOG during launch (see `traceLaunch`).
    static func timed(_ name: @autoclosure () -> String, _ body: () -> Void) {
        guard traceLaunch, enabled else { body(); return }
        let s = CACurrentMediaTime()
        if let f = traceFrom, s - f > traceSeconds { body(); return }
        let e0 = contentMs
        body()
        let ms = (CACurrentMediaTime() - s) * 1000 - (contentMs - e0)   // first content inside is counted on its own
        if ms > traceMinMs { record(name(), ms) }
    }

    /// `timed` for a body with a result.
    static func timedValue<T>(_ name: @autoclosure () -> String, _ body: () -> T) -> T {
        var r: T!
        timed(name()) { r = body() }
        return r
    }

    /// [warmups] The shown screen's first content at launch (its show once built, the first rows into Perform's pane):
    /// recorded like any step (the 4 ms budget; Perform's first build is sliced, `ShellSlicedScreen`). Not counted
    /// again by an enclosing `timed` block.
    private static var contentMs = 0.0
    static func content(_ name: String, _ ms: Double) {
        guard enabled else { return }
        contentMs += ms
        record(name, ms)
    }
    /// Runs `body` (the shown screen's show) and records it when it took over 1 ms at launch.
    static func content(_ name: @autoclosure () -> String, _ body: () -> Void) {
        guard traceLaunch, enabled, let f = traceFrom, CACurrentMediaTime() - f <= traceSeconds else { body(); return }
        let s = CACurrentMediaTime()
        body()
        let ms = (CACurrentMediaTime() - s) * 1000
        if ms > traceMinMs { content(name(), ms) }
    }

    // MARK: launch

    private static var launchSteps: [(String, @MainActor () -> Void)] = []
    static func atLaunch(_ name: String, _ body: @escaping @MainActor () -> Void) { launchSteps.append((name, body)) }

    /// Called once by the app delegate before the first window: launch warm-ups within the budget, the rest queued.
    static func runLaunch() {
        let steps = launchSteps
        launchSteps = []
        guard enabled else { return }
        let t0 = CACurrentMediaTime()
        traceFrom = t0
        for (name, body) in steps {
            if (CACurrentMediaTime() - t0) * 1000 >= launchBudgetMs {
                idle(name) { body(); return false }
                continue
            }
            let s = CACurrentMediaTime()
            body()
            log.append(("launch " + name, (CACurrentMediaTime() - s) * 1000))
        }
        launchMs = (CACurrentMediaTime() - t0) * 1000
    }

    // MARK: idle

    private static var queue: [(String, Step)] = [] {
        didSet { SummitVeilWalkAll = ObjCBool(enabled && !queue.isEmpty) }   // [r31] warm-ups draw hidden screens: every one in each display pass
    }
    /// Queued idle steps (tests wait for 0).
    static var pending: Int { queue.count }

    static func idle(_ name: String, _ step: @escaping Step) {
        queue.append((name, step))
        kick()
    }
    /// [r32] `idle`, but queued only once things are quiet: while a step waits in the queue every display pass walks all
    /// the hidden screens (`SummitVeilWalkAll`), so one queued by a click slowed the frames that answer the click.
    static func idleLater(_ name: String, after s: TimeInterval = 0.8, _ step: @escaping Step) {
        RunLoop.main.add(Timer(timeInterval: s, repeats: false) { _ in MainActor.assumeIsolated { idle(name, step) } }, forMode: .common)
    }
    /// The next piece of a build already under way: runs before the other queued steps, in a later run-loop turn.
    static func next(_ name: String = "next", _ body: @escaping @MainActor () -> Void) {
        queue.insert((name, { body(); return false }), at: 0)
        kick()
    }

    /// The shell hands over a view in its window: its display link paces the steps.
    static func attach(_ view: NSView) {
        guard view.window != nil else { return }
        if clock !== view { clock = view; link?.invalidate(); link = nil }
        if started == nil { started = CACurrentMediaTime() }
        watchInput()
        kick()
    }

    /// Tests: forget everything queued and recorded, back to the default (off in UI QA).
    static func reset() {
        queue = []; log = []; overruns = []; lastInput = 0; deferredByInput = 0
        stop()
        clock = nil; started = nil
        enabled = false
    }

    /// CPU time this thread has used, ms.
    private static func cpuMs() -> Double { Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) / 1e6 }

    // MARK: driver

    private static weak var clock: NSView?
    private static var started: Double?
    private static var link: CADisplayLink?
    private static var timer: Timer?
    private static var lastTick = 0.0
    private static var turnScheduled = false
    /// The vsync the work must leave room before.
    private static var deadline = 0.0

    private final class Target: NSObject {
        @objc func tick(_ l: CADisplayLink) { MainActor.assumeIsolated { Prewarm.linkTick(l) } }
    }
    private static let target = Target()

    /// Wired by AppModel to `LiveActivityGate.shared.isActive` so idle prewarm yields during live sets.
    static var isLiveHeld: @MainActor () -> Bool = { false }

    static func kick() {
        guard enabled, !isLiveHeld(), !queue.isEmpty, let clock, clock.window != nil else { return }
        if link == nil {
            let l = clock.displayLink(target: target, selector: #selector(Target.tick(_:)))
            l.add(to: .main, forMode: .default)
            link = l
            RuntimeWatchdog.shared.noteDisplayLinkActive("prewarm", active: true)
        }
        if timer == nil {
            let t = Timer(timeInterval: 1.0 / 120, repeats: true) { _ in MainActor.assumeIsolated { Prewarm.timerTick() } }
            RunLoop.main.add(t, forMode: .default)
            timer = t
        }
    }
    private static func stop() {
        link?.invalidate(); link = nil
        timer?.invalidate(); timer = nil
        RuntimeWatchdog.shared.noteDisplayLinkActive("prewarm", active: false)
    }

    private static func linkTick(_ l: CADisplayLink) {
        lastTick = CACurrentMediaTime()
        RuntimeWatchdog.shared.noteDisplayLinkFrame("prewarm", now: lastTick)
        deadline = l.targetTimestamp
        runOne()
    }
    /// No display-link tick for a while (hidden / invisible windows): the timer stands in, assuming a 120 Hz frame.
    private static func timerTick() {
        let now = CACurrentMediaTime()
        guard now - lastTick > 0.03 else { return }
        deadline = now + 1.0 / 120
        runOne()
    }

    private static func runOne() {
        guard enabled, let clock, clock.window != nil else { stop(); return }
        guard !isLiveHeld() else { stop(); return }
        guard !queue.isEmpty else { stop(); return }
        let now = CACurrentMediaTime()
        guard let started, now - started >= startDelay else { return }
        guard (deadline - now) * 1000 > frameMarginMs else { return }   // a frame is nearly due: yield
        guard now - lastInput >= inputQuiet, NSEvent.pressedMouseButtons == 0 else { deferredByInput += 1; return }   // the user is acting
        let (name, step) = queue.removeFirst()
        let cpu0 = logDrain ? cpuMs() : 0
        var more = false
        SummitVeilDraw { more = step() }   // what a step draws in a hidden screen is meant
        let ms = (CACurrentMediaTime() - now) * 1000
        // [swshell] Main-thread CPU beside wall time: a step that is slow only because the Mac is busy shows it.
        if logDrain, ms > traceMinMs { FileHandle.standardError.write(Data(String(format: "[prewarm] step %@ | %.2f wall | %.2f cpu\n", name, ms, cpuMs() - cpu0).utf8)) }
        log.append((name, ms))
        if ms > stepBudgetMs { overruns.append((name, ms)) }
        if more { queue.insert((name, step), at: 0) }
        if queue.isEmpty, logDrain {   // SUMMIT_LAUNCH_LOG=1: every idle step once the queue drains (release app, snapshot mode)
            let idle = log.filter { !$0.0.hasPrefix("launch ") }
            FileHandle.standardError.write(Data(String(format: "[prewarm] drained %.0f ms after the shell's window: %d steps, worst %.1f ms, %d over %.0f ms: %@\n",
                (CACurrentMediaTime() - started) * 1000, idle.count, idle.map(\.1).max() ?? 0, overruns.count, stepBudgetMs,
                overruns.map { String(format: "%@ %.1f", $0.0, $0.1) }.joined(separator: ", ")).utf8))
            // [warmups] The slowest steps and the named warm-ups, for the report.
            let top = idle.sorted { $0.1 > $1.1 }.prefix(24).filter { $0.1 > 2.0 } + idle.filter { $0.0.contains("warm") }
            FileHandle.standardError.write(Data(("[prewarm] slowest: " + top.map { String(format: "%@ %.2f", $0.0, $0.1) }.joined(separator: ", ") + "\n").utf8))
        }
        // Room left before the frame: another step in the next run-loop turn (never two in one turn).
        if !queue.isEmpty, !turnScheduled, (deadline - CACurrentMediaTime()) * 1000 > frameMarginMs + 1 {   // runOne re-checks input
            turnScheduled = true
            RunLoop.main.perform(inModes: [.default]) { MainActor.assumeIsolated { turnScheduled = false; runOne() } }
        }
    }
}
