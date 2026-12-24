import AppKit
import CoreVideo
import Metal
import QuartzCore

/// [zerolag] Measurement side of `ZeroLagProofTests`: what reached the glass, when, and what the main thread did.
///
/// - **Presented frames**: a 4×4 pt `CAMetalLayer` in the corner of the window presents one drawable per display-link
///   tick (`NSView.displayLink`, 120 Hz requested, main run loop, common modes: it keeps ticking inside menu, slider
///   and scroll tracking loops). `addPresentedHandler` gives the time each drawable really hit the display, so a main
///   thread that misses a tick, or a window-server transaction that's late, shows up as a long presented-frame
///   interval or a drawable that never presented. This is the user's "did it stutter" in numbers.
/// - **Input → next presented frame**: every synthetic event the driver posts is attached to the first tick after the
///   main run loop went idle following the post (`beforeWaiting`: the event was dequeued and handled, also inside a
///   nested tracking loop), and resolved to that drawable's presented time.
/// - **Main-thread work per frame**: the main thread's CPU time between ticks; every run-loop pass (after waiting →
///   before waiting) in every mode.
@MainActor
final class ZLProbe: NSObject {
    struct Sample { var tick: Double; var at: Double }
    private let lock = NSLock()
    nonisolated(unsafe) private var _presented: [Sample] = []
    nonisolated(unsafe) private var _lost: [Double] = []          // ticks whose drawable never presented
    nonisolated(unsafe) private var _latency: [(post: Double, at: Double)] = []
    nonisolated(unsafe) private var _inFlight = 0
    /// Input post → the vsync the first frame after it was handled is aimed at (the app's part of the latency).
    private(set) var frameLatency: [(post: Double, target: Double)] = []
    nonisolated(unsafe) private var _carry: [Double] = []          // inputs of a lost drawable: the next frame takes them
    private(set) var ticks: [(t: Double, cpuMs: Double)] = []
    private(set) var noDrawable: [Double] = []
    private(set) var passes: [(start: Double, ms: Double)] = []
    private var pending: [Double] = []
    private var drainedAt = 0.0
    private var passStart = 0.0, passCPU = 0.0
    /// SUMMIT_ZEROLAG_PASSES=<ms>: every longer pass with its CPU (this thread) and when it came.
    static let passLog = Double(ProcessInfo.processInfo.environment["SUMMIT_ZEROLAG_PASSES"] ?? "")
    private(set) var longPasses: [(start: Double, ms: Double, cpu: Double)] = []
    private var lastCPU = 0.0
    private var observer: CFRunLoopObserver?
    private let layer = CAMetalLayer()
    private let device: MTLDevice
    private let queue: MTLCommandQueue
    private var link: CADisplayLink?
    private var flip = false
    let period: Double

    static func threadCPU() -> Double { var t = timespec(); clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t); return Double(t.tv_sec) + Double(t.tv_nsec) / 1e9 }

    /// Hidden mode (the invisible harness window, no display link, no glass): a 120 Hz timer plays the display cycle
    /// (`displayIfNeeded` + `CATransaction.flush`, what AppKit does for a visible window); intervals are between frame
    /// ticks the main thread served, latency is input → that frame's commit.
    let hidden: Bool
    private var hiddenTimer: Timer?
    private weak var hiddenWindow: NSWindow?

    init?(view: NSView, hz: Int, hidden: Bool = false) {
        guard let d = MTLCreateSystemDefaultDevice(), let q = d.makeCommandQueue(), let host = view.layer else { return nil }
        device = d; queue = q
        self.hidden = hidden
        period = 1.0 / Double(hz)
        super.init()
        layer.device = d
        layer.pixelFormat = .bgra8Unorm
        layer.framebufferOnly = true
        layer.maximumDrawableCount = 3
        layer.displaySyncEnabled = true
        layer.frame = CGRect(x: 0, y: 0, width: 4, height: 4)
        layer.drawableSize = CGSize(width: 8, height: 8)
        layer.zPosition = 10_000
        host.addSublayer(layer)
        let o = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.afterWaiting.rawValue | CFRunLoopActivity.beforeWaiting.rawValue, true, 0) { [weak self] _, a in
            MainActor.assumeIsolated {
                guard let self else { return }
                let c0 = ZLProbe.threadCPU()
                defer { ZLDriver.ownCPU += ZLProbe.threadCPU() - c0 }
                let now = CACurrentMediaTime()
                if a == .afterWaiting { self.passStart = now; self.wokeAt = now; if Self.passLog != nil { self.passCPU = Self.threadCPU() } } else {
                    if let lim = Self.passLog, self.passStart > 0, (now - self.passStart) * 1000 > lim { self.longPasses.append((self.passStart, (now - self.passStart) * 1000, (Self.threadCPU() - self.passCPU) * 1000)) }
                    self.drainedAt = now; self.sleptAt = now
                    if self.passStart > 0 { self.passes.append((self.passStart, (now - self.passStart) * 1000)); self.passStart = 0 }
                }
            }
        }
        observer = o
        CFRunLoopAddObserver(CFRunLoopGetMain(), o, .commonModes)
        lastCPU = Self.threadCPU()
        if hidden {
            startTrace()
            startVsync(view.window)
            hiddenWindow = view.window
            let t = Timer(timeInterval: period, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.hiddenTick() } }
            t.tolerance = 0
            RunLoop.main.add(t, forMode: .common)
            hiddenTimer = t
            return
        }
        let l = view.displayLink(target: self, selector: #selector(tick(_:)))
        l.preferredFrameRateRange = CAFrameRateRange(minimum: Float(hz), maximum: Float(hz), preferred: Float(hz))
        l.add(to: .main, forMode: .common)
        link = l
    }

    /// [aklower] SUMMIT_ZEROLAG_TRACE=1: every run-loop activity (any mode) and event dispatch, printed around each frame
    /// gap over the gate, so a long frame shows whether main was busy, asleep or waiting in another mode.
    static let traceOn = ProcessInfo.processInfo.environment["SUMMIT_ZEROLAG_TRACE"] != nil
    nonisolated(unsafe) static var trace: [(t: Double, what: String, cpu: Double)] = []
    private var traceObserver: CFRunLoopObserver?
    private var monitor: Any?
    private var lastTick = 0.0
    static func note(_ s: String) { if traceOn { trace.append((CACurrentMediaTime(), s, threadCPU())) } }
    private func startTrace() {
        guard Self.traceOn else { return }
        let o = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.allActivities.rawValue, true, -1_000_000) { _, a in
            let m = CFRunLoopCopyCurrentMode(CFRunLoopGetMain()).map { $0.rawValue as String } ?? "?"
            let n: String
            switch a {
            case .entry: n = "entry"; case .beforeTimers: n = "timers"; case .beforeSources: n = "sources"
            case .beforeWaiting: n = "sleep"; case .afterWaiting: n = "wake"; case .exit: n = "exit"; default: n = "?"
            }
            ZLProbe.note("\(n) \(m == "kCFRunLoopDefaultMode" ? "default" : m == "NSEventTrackingRunLoopMode" ? "tracking" : m)")
        }
        traceObserver = o
        // Every mode the main run loop runs in, not only the common ones: a private-mode wait shows up too.
        CFRunLoopAddObserver(CFRunLoopGetMain(), o, .commonModes)
        for m in ["kCFRunLoopDefaultMode", "NSEventTrackingRunLoopMode", "NSModalPanelRunLoopMode", "com.apple.TSMRunLoopMode",
                  "NSTextInputContextRunLoopMode", "_kCFRunLoopRunModeNotFound"] where !["kCFRunLoopDefaultMode", "NSEventTrackingRunLoopMode", "NSModalPanelRunLoopMode"].contains(m) {
            CFRunLoopAddObserver(CFRunLoopGetMain(), o, CFRunLoopMode(rawValue: m as CFString))
        }
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .leftMouseDown, .leftMouseUp]) { e in
            ZLProbe.note("event \(e.type.rawValue)\(e.type == .keyDown || e.type == .keyUp ? " " + (e.characters ?? "") : "")"); return e
        }
    }
    private func traceGap(_ now: Double) {
        guard Self.traceOn, lastTick > 0, (now - lastTick) * 1000 > 12.3 else { return }
        var out = String(format: "zerolag trace: frame gap %.1f ms\n", (now - lastTick) * 1000)
        var prev = lastTick, pc = Self.trace.last { $0.t <= lastTick }?.cpu ?? 0
        for e in Self.trace where e.t >= lastTick - 0.002 && e.t <= now {
            out += String(format: "  +%6.2f ms (dt %5.2f, cpu %5.2f) %@\n", (e.t - lastTick) * 1000, (e.t - prev) * 1000, (e.cpu - pc) * 1000, e.what)
            prev = e.t; pc = e.cpu
        }
        out += String(format: "  +%6.2f ms (dt %5.2f, cpu %5.2f) this tick\n", (now - lastTick) * 1000, (now - prev) * 1000, (Self.threadCPU() - pc) * 1000)
        print(out)
    }

    /// [aklower] The main thread's last sleep (run loop waiting) and wake, for the idle-late tick rule below.
    private var sleptAt = 0.0, wokeAt = 0.0
    /// Ticks the idle-late rule would excuse (gap, from lastTick to the tick): checked against the display link's truth.
    private(set) var excusable: [(from: Double, to: Double)] = []

    private func hiddenTick() {
        let now = CACurrentMediaTime()
        traceGap(now)
        // [aklower] A tick late while the main thread slept through the deadline (the OS woke it late): recorded so the
        // run can check it against the display link (ZLProbe.vsyncTruth). It still counts in full here: the check found
        // one such tick on a real dropped vsync, so excusing them by rule isn't safe.
        let deadline = lastTick + period
        let presentAt = now
        if lastTick > 0, now - deadline > period * 0.25, wokeAt > sleptAt, sleptAt < now, now - wokeAt < 0.001, wokeAt > deadline {
            excusable.append((lastTick, now))
        }
        lastTick = now
        if Self.traceOn, Self.trace.count > 20_000 { Self.trace.removeFirst(10_000) }
        let cpu = Self.threadCPU()
        ticks.append((now, (cpu - lastCPU) * 1000))
        let inputs = pending.filter { $0 < drainedAt }
        pending.removeAll { $0 < drainedAt }
        let d0 = Self.threadCPU()
        ZLDriver.ownCPU += d0 - cpu
        hiddenWindow?.displayIfNeeded()   // the app's frame (what AppKit does for a visible window)
        CATransaction.flush()
        if Self.traceOn { Self.note(String(format: "frame (display+flush %.2f ms)", (CACurrentMediaTime() - now) * 1000)) }
        let end = CACurrentMediaTime()
        lastCPU = Self.threadCPU()
        let at = presentAt + (end - now)   // the frame's own drawing (display + flush) on top
        for p in inputs { frameLatency.append((p, min(end, at))) }
        lock.withLock { _presented.append(Sample(tick: now, at: min(now, at))) }
    }

    // MARK: ground truth: the real display's vsyncs vs the main thread's commits

    /// [aklower] The display the window is on, its real vsyncs (CVDisplayLink, on its own thread: nothing added to the
    /// main thread), and when the main thread finished a commit (after Core Animation's commit observer, at
    /// beforeWaiting / exit) or slept. A vsync is dropped when the main thread was busy for the whole refresh interval
    /// before it: no commit finished and it never went to sleep in it (the frame that vsync shows had to be committed
    /// in that interval). Idle (asleep) is never a drop, however late a timer fires.
    private let vsyncLock = NSLock()
    nonisolated(unsafe) private var _vsyncs: [Double] = []
    nonisolated(unsafe) private(set) var vsyncPeriod = 1.0 / 120
    private var cvLink: CVDisplayLink?
    private var commitEnds: [Double] = []
    private var sleeps: [(from: Double, to: Double)] = []
    private var sleepFrom = 0.0
    private var lateObserver: CFRunLoopObserver?, earlyObserver: CFRunLoopObserver?

    private func startVsync(_ w: NSWindow?) {
        guard let num = (w?.screen ?? NSScreen.main)?.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else { return }
        var link: CVDisplayLink?
        guard CVDisplayLinkCreateWithCGDisplay(CGDirectDisplayID(num.uint32Value), &link) == kCVReturnSuccess, let link else { return }
        let me = Unmanaged.passUnretained(self).toOpaque()
        CVDisplayLinkSetOutputCallback(link, { _, now, _, _, _, ctx in
            guard let ctx else { return kCVReturnSuccess }
            let probe = Unmanaged<ZLProbe>.fromOpaque(ctx).takeUnretainedValue()
            let t = ZLProbe.seconds(now.pointee.hostTime)
            let period = now.pointee.videoRefreshPeriod > 0 && now.pointee.videoTimeScale > 0
                ? Double(now.pointee.videoRefreshPeriod) / Double(now.pointee.videoTimeScale) : 0
            probe.vsyncLock.lock()
            probe._vsyncs.append(t)
            if period > 0 { probe.vsyncPeriod = period }
            probe.vsyncLock.unlock()
            return kCVReturnSuccess
        }, me)
        CVDisplayLinkStart(link)
        cvLink = link
        // After Core Animation's commit (its observer is at order 2,000,000): the commit has finished.
        let late = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue, true, 2_100_000) { [weak self] _, a in
            MainActor.assumeIsolated {
                guard let self else { return }
                let t = CACurrentMediaTime()
                self.commitEnds.append(t)
                if a == .beforeWaiting { self.sleepFrom = t }
            }
        }
        let early = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.afterWaiting.rawValue, true, -2_100_000) { [weak self] _, _ in
            MainActor.assumeIsolated {
                guard let self, self.sleepFrom > 0 else { return }
                self.sleeps.append((self.sleepFrom, CACurrentMediaTime())); self.sleepFrom = 0
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), late, .commonModes)
        CFRunLoopAddObserver(CFRunLoopGetMain(), early, .commonModes)
        lateObserver = late; earlyObserver = early
    }

    nonisolated static let timebase: mach_timebase_info_data_t = { var tb = mach_timebase_info_data_t(); mach_timebase_info(&tb); return tb }()
    nonisolated static func seconds(_ host: UInt64) -> Double { Double(host) * Double(timebase.numer) / Double(timebase.denom) / 1e9 }

    struct VsyncTruth {
        var vsyncs = 0, dropped = 0
        var maxMs = 0.0                  // longest time a vsync showed no new commit: (dropped run + 1) × period
        var drops: [Double] = []         // the dropped vsyncs
    }

    /// The display-link rule over [t0, t1].
    func vsyncTruth(_ t0: Double, _ t1: Double) -> VsyncTruth? {
        guard cvLink != nil else { return nil }
        let vs = vsyncLock.withLock { _vsyncs }.filter { $0 >= t0 - vsyncPeriod && $0 <= t1 }
        guard vs.count > 2 else { return nil }
        let commits = commitEnds.filter { $0 >= t0 - 1 && $0 <= t1 + 1 }
        var sl = sleeps.filter { $0.to >= t0 - 1 && $0.from <= t1 + 1 }
        if sleepFrom > 0 { sl.append((sleepFrom, .infinity)) }   // asleep right now
        var r = VsyncTruth()
        var run = 0, worst = 0
        var ci = 0
        for k in vs.indices.dropFirst() {
            let a = vs[k - 1], b = vs[k]
            r.vsyncs += 1
            while ci < commits.count, commits[ci] <= a { ci += 1 }
            let committed = ci < commits.count && commits[ci] <= b
            let slept = sl.contains { $0.from < b && $0.to > a }
            if !committed && !slept {
                r.dropped += 1; r.drops.append(b); run += 1; worst = max(worst, run)
            } else { run = 0 }
        }
        r.maxMs = Double(worst + 1) * vsyncPeriod * 1000
        return r
    }

    func stop() {
        if let l = cvLink { CVDisplayLinkStop(l); cvLink = nil }
        for o in [lateObserver, earlyObserver].compactMap({ $0 }) { CFRunLoopRemoveObserver(CFRunLoopGetMain(), o, .commonModes) }
        lateObserver = nil; earlyObserver = nil
        hiddenTimer?.invalidate(); hiddenTimer = nil
        link?.invalidate(); link = nil
        if let o = observer { CFRunLoopRemoveObserver(CFRunLoopGetMain(), o, .commonModes) }
        observer = nil
        layer.removeFromSuperlayer()
    }

    /// An input was posted now (resolved at the first frame after the run loop handled it).
    func input(post t: Double) { pending.append(t) }

    @objc private func tick(_ l: CADisplayLink) {
        let now = CACurrentMediaTime()
        let cpu = Self.threadCPU()
        ticks.append((now, (cpu - lastCPU) * 1000))
        lastCPU = cpu
        var inputs = pending.filter { $0 < drainedAt }
        pending.removeAll { $0 < drainedAt }
        lock.withLock { inputs += _carry; _carry = [] }
        for p in inputs { frameLatency.append((p, l.targetTimestamp)) }
        // Never block the main thread on the compositor (nextDrawable waits when every drawable is still queued): a
        // backed-up compositor shows as a long presented-frame interval instead.
        let busy = lock.withLock { _inFlight >= 3 }
        guard !busy, let dr = layer.nextDrawable(), let cb = queue.makeCommandBuffer() else {
            noDrawable.append(now)
            return
        }
        flip.toggle()
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = dr.texture
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].storeAction = .store
        pass.colorAttachments[0].clearColor = flip ? MTLClearColor(red: 0.07, green: 0.07, blue: 0.08, alpha: 1) : MTLClearColor(red: 0.08, green: 0.07, blue: 0.07, alpha: 1)
        cb.makeRenderCommandEncoder(descriptor: pass)?.endEncoding()
        let ins = inputs
        lock.withLock { _inFlight += 1 }
        dr.addPresentedHandler { [weak self] d in self?.presented(tick: now, at: d.presentedTime, inputs: ins) }
        cb.present(dr)
        cb.commit()
    }

    nonisolated private func presented(tick: Double, at: Double, inputs: [Double]) {
        lock.withLock {
            _inFlight -= 1
            if at <= 0 { _lost.append(tick); _carry += inputs; return }
            _presented.append(Sample(tick: tick, at: at))
            for p in inputs { _latency.append((p, at)) }
        }
    }

    struct Window {
        var intervals: [Double]          // ms between consecutive presented frames
        var dropped: Int                 // 120 Hz slots without a new frame
        var lost: Int                    // drawables that never presented + ticks without a drawable
        var latency: [Double]            // ms input post → the vsync of the first frame after it was handled
        var glass: [Double]              // ms input post → that frame's presentedTime (incl. the compositor's pipeline)
        var backlog: Int                 // ticks skipped because the compositor still held 2 drawables
        var cpuPerFrame: [Double]        // ms main-thread CPU between ticks
        var passes: [Double]             // ms per main run-loop pass
        var frames: Int
    }

    /// Everything measured in [t0, t1].
    func window(_ t0: Double, _ t1: Double) -> Window {
        let (pres, lost, lat) = lock.withLock { (_presented, _lost, _latency) }
        // The last frame before the window too: a hang that starts with the input is the gap from that frame.
        let before = pres.filter { $0.tick < t0 }.max { $0.at < $1.at }.map { [$0.at] } ?? []
        let ps = before + pres.filter { $0.tick >= t0 && $0.tick <= t1 }.map(\.at).sorted()
        var iv: [Double] = []
        for i in ps.indices.dropFirst() { iv.append((ps[i] - ps[i - 1]) * 1000) }
        let dropped = iv.reduce(0) { $0 + max(0, Int(($1 / (period * 1000)).rounded()) - 1) }
        let g = lat.filter { $0.post >= t0 && $0.post <= t1 }.map { ($0.at - $0.post) * 1000 }
        let l = frameLatency.filter { $0.post >= t0 && $0.post <= t1 }.map { ($0.target - $0.post) * 1000 }
        return Window(intervals: iv, dropped: dropped,
                      lost: lost.filter { $0 >= t0 && $0 <= t1 }.count,
                      latency: l, glass: g, backlog: noDrawable.filter { $0 >= t0 && $0 <= t1 }.count, cpuPerFrame: ticks.filter { $0.t >= t0 && $0.t <= t1 }.map(\.cpuMs),
                      passes: passes.filter { $0.start >= t0 && $0.start <= t1 }.map(\.ms), frames: ps.count - before.count)
    }

    /// First presented frame at or after `t` (for "menu open → on glass").
    func firstPresented(after t: Double) -> Double? {
        lock.withLock { _presented.first { $0.tick >= t }?.at }
    }

    /// Presented-frame intervals (ms) with their times, for the report's graphs.
    func series(_ t0: Double, _ t1: Double) -> [Double] {
        let all = lock.withLock { _presented }
        let before = all.filter { $0.tick < t0 }.max { $0.at < $1.at }.map { [$0.at] } ?? []
        let ps = before + all.filter { $0.tick >= t0 && $0.tick <= t1 }.map(\.at).sorted()
        return ps.indices.dropFirst().map { (ps[$0] - ps[$0 - 1]) * 1000 }
    }
}

/// [zerolag] Posts synthetic events at their scheduled times from a 1 ms timer in the common run-loop modes, so they
/// arrive while a menu, a slider or a scroll is tracking, through `NSApp.postEvent` → the app's (or the tracking
/// loop's) `nextEvent` → `sendEvent`: AppKit's real event path. Scroll events the queue can't route (no window) are
/// sent to the window directly.
@MainActor
final class ZLDriver {
    let window: NSWindow
    let probe: ZLProbe
    private var queue: [(at: Double, make: () -> NSEvent?)] = []
    private var timer: Timer?
    /// Called every timer tick (1 ms) while set: the menu script.
    var busy: Bool { !queue.isEmpty || onTick != nil }
    private var eventNumber = 1

    /// [aklower] The harness's own main-thread time (driver posts, menu script ticks), for its self-check.
    static var ownCPU = 0.0
    /// Old behaviour (a 1 ms polling timer: 8 extra run-loop passes a frame): SUMMIT_ZEROLAG_OLDHARNESS=1.
    static let polling = ProcessInfo.processInfo.environment["SUMMIT_ZEROLAG_OLDHARNESS"] != nil
    var onTick: (() -> Void)? { didSet { reschedule() } }

    init(window: NSWindow, probe: ZLProbe) {
        self.window = window; self.probe = probe
        if Self.polling {
            let t = Timer(timeInterval: 0.001, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.fire() } }
            RunLoop.main.add(t, forMode: .common)
            timer = t
        }
    }
    func stop() { timer?.invalidate(); timer = nil; stopped = true }
    private var stopped = false

    /// [aklower] Wake the main run loop only when something is due: a one-shot timer at the next event's time (the
    /// 1 ms poll while the menu script runs: it reacts to the menu between keys).
    private func reschedule() {
        guard !Self.polling, !stopped else { return }
        timer?.invalidate(); timer = nil
        let next: Double? = onTick != nil ? CACurrentMediaTime() + 0.001 : queue.first?.at
        guard let next else { return }
        let t = Timer(fire: Date(timeIntervalSinceNow: max(0, next - CACurrentMediaTime())), interval: 0, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.fire() }
        }
        t.tolerance = 0
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    /// `events`: (seconds from now, event maker). The maker runs at post time (fresh timestamp / location).
    func schedule(_ events: [(Double, () -> NSEvent?)]) {
        let now = CACurrentMediaTime()
        queue += events.map { (now + $0.0, $0.1) }
        queue.sort { $0.at < $1.at }
        reschedule()
    }

    func post(_ e: NSEvent) {
        if e.type == .scrollWheel, e.window == nil { window.sendEvent(e) } else { NSApp.postEvent(e, atStart: false) }
        probe.input(post: CACurrentMediaTime())
    }

    private func fire() {
        let c0 = ZLProbe.threadCPU()
        let now = CACurrentMediaTime()
        // The event makers are the scenario's own actions (a click, a driven scroll step): not harness time.
        var app = 0.0
        while let f = queue.first, f.at <= now {
            queue.removeFirst()
            let a0 = ZLProbe.threadCPU()
            let e = f.make()
            if let e { post(e) }
            app += ZLProbe.threadCPU() - a0
        }
        onTick?()
        Self.ownCPU += ZLProbe.threadCPU() - c0 - app
        reschedule()
    }

    // MARK: event makers (window coordinates, top-left origin like the anchors)

    func base(_ p: CGPoint) -> NSPoint { NSPoint(x: p.x, y: (window.contentView?.bounds.height ?? 0) - p.y) }

    func mouse(_ type: NSEvent.EventType, _ p: CGPoint, clicks: Int = 1) -> NSEvent? {
        eventNumber += 1
        return NSEvent.mouseEvent(with: type, location: base(p), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                  windowNumber: window.windowNumber, context: nil, eventNumber: eventNumber, clickCount: clicks,
                                  pressure: type == .leftMouseUp || type == .rightMouseUp ? 0 : 1)
    }

    static let down = (code: UInt16(125), ch: String(UnicodeScalar(NSDownArrowFunctionKey)!))
    static let up = (code: UInt16(126), ch: String(UnicodeScalar(NSUpArrowFunctionKey)!))
    static let right = (code: UInt16(124), ch: String(UnicodeScalar(NSRightArrowFunctionKey)!))
    static let left = (code: UInt16(123), ch: String(UnicodeScalar(NSLeftArrowFunctionKey)!))
    static let escape = (code: UInt16(53), ch: "\u{1b}")
    static let delete = (code: UInt16(51), ch: "\u{7f}")

    func key(_ type: NSEvent.EventType, _ k: (code: UInt16, ch: String)) -> NSEvent? {
        let fn: NSEvent.ModifierFlags = k.ch.unicodeScalars.first.map { $0.value >= 0xF700 } == true ? [.function, .numericPad] : []
        return NSEvent.keyEvent(with: type, location: .zero, modifierFlags: fn, timestamp: ProcessInfo.processInfo.systemUptime,
                                windowNumber: window.windowNumber, context: nil, characters: k.ch, charactersIgnoringModifiers: k.ch,
                                isARepeat: false, keyCode: k.code)
    }
    static func keyCode(_ c: Character) -> UInt16 {
        let map: [Character: UInt16] = ["a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12,
                                        "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23,
                                        "9": 25, "7": 26, "8": 28, "0": 29, "o": 31, "u": 32, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40,
                                        "n": 45, "m": 46, " ": 49]
        return map[c] ?? 0
    }

    /// A trackpad-like scroll event (continuous, with gesture and momentum phases), at `p` in window coordinates.
    func scroll(_ p: CGPoint, dy: Double, phase: Int64, momentum: Int64) -> NSEvent? {
        guard let cg = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: Int32(dy.rounded()), wheel2: 0, wheel3: 0) else { return nil }
        cg.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
        cg.setIntegerValueField(.scrollWheelEventScrollPhase, value: phase)
        cg.setIntegerValueField(.scrollWheelEventMomentumPhase, value: momentum)
        cg.setIntegerValueField(.scrollWheelEventPointDeltaAxis1, value: Int64(dy.rounded()))
        cg.setDoubleValueField(.scrollWheelEventFixedPtDeltaAxis1, value: dy)
        let sp = window.convertPoint(toScreen: base(p))
        let primaryH = NSScreen.screens.first?.frame.height ?? 0
        cg.location = CGPoint(x: sp.x, y: primaryH - sp.y)
        cg.setIntegerValueField(.mouseEventWindowUnderMousePointer, value: Int64(window.windowNumber))
        cg.setIntegerValueField(.mouseEventWindowUnderMousePointerThatCanHandleThisEvent, value: Int64(window.windowNumber))
        guard let e = NSEvent(cgEvent: cg) else { return nil }
        if e.window != nil { return e }
        // No window: `locationInWindow` is the event's screen location, and `post` sends it to the window directly.
        let b = base(p)
        cg.location = CGPoint(x: b.x, y: primaryH - b.y)
        return NSEvent(cgEvent: cg)
    }

    /// A fast two-finger flick at 120 events/s: 10 gesture events, release, ~0.8 s of momentum decaying to 0.
    /// `dir` +1 = content moves up (scroll down the list).
    func flick(_ p: CGPoint, dir: Double, speed: Double = 90) -> [(Double, () -> NSEvent?)] {
        var ev: [(Double, () -> NSEvent?)] = []
        var t = 0.0
        let dt = 1.0 / 120
        let s = -dir   // AppKit: negative deltaY scrolls the document down
        ev.append((t, { [unowned self] in self.scroll(p, dy: 0, phase: 128 /* mayBegin */, momentum: 0) })); t += dt
        for i in 0..<10 {
            let v = speed * Double(i + 1) / 10
            ev.append((t, { [unowned self] in self.scroll(p, dy: s * v, phase: i == 0 ? 1 : 2, momentum: 0) })); t += dt
        }
        ev.append((t, { [unowned self] in self.scroll(p, dy: 0, phase: 4, momentum: 0) })); t += dt
        var v = speed
        var first = true
        while v > 1 {
            let vv = v, f = first
            ev.append((t, { [unowned self] in self.scroll(p, dy: s * vv, phase: 0, momentum: f ? 1 : 2) })); t += dt
            v *= 0.95; first = false
        }
        ev.append((t, { [unowned self] in self.scroll(p, dy: 0, phase: 0, momentum: 3) }))
        return ev
    }

    func click(_ p: CGPoint, at t0: Double = 0, right: Bool = false) -> [(Double, () -> NSEvent?)] {
        [(t0, { [unowned self] in self.mouse(right ? .rightMouseDown : .leftMouseDown, p) }),
         (t0 + 0.004, { [unowned self] in self.mouse(right ? .rightMouseUp : .leftMouseUp, p) })]
    }

    func drag(from p: CGPoint, by d: CGSize, seconds: Double = 0.5) -> [(Double, () -> NSEvent?)] {
        var ev: [(Double, () -> NSEvent?)] = [(0, { [unowned self] in self.mouse(.leftMouseDown, p) })]
        let n = Int(seconds * 120)
        for i in 1...n {
            // Out and back: a knob turned up and down again.
            let f = Double(i) / Double(n)
            let k = f < 0.5 ? f * 2 : (1 - f) * 2
            let q = CGPoint(x: p.x + d.width * k, y: p.y + d.height * k)
            ev.append((Double(i) / 120, { [unowned self] in self.mouse(.leftMouseDragged, q) }))
        }
        ev.append((Double(n + 1) / 120, { [unowned self] in self.mouse(.leftMouseUp, p) }))
        return ev
    }

    func type(_ text: String, cps: Double = 12) -> [(Double, () -> NSEvent?)] {
        var ev: [(Double, () -> NSEvent?)] = []
        var t = 0.0
        for c in text {
            let k = (code: Self.keyCode(c), ch: String(c))
            ev.append((t, { [unowned self] in self.key(.keyDown, k) }))
            ev.append((t + 0.03, { [unowned self] in self.key(.keyUp, k) }))
            t += 1 / cps
        }
        for _ in text {
            ev.append((t, { [unowned self] in self.key(.keyDown, Self.delete) }))
            ev.append((t + 0.02, { [unowned self] in self.key(.keyUp, Self.delete) }))
            t += 1 / (cps * 1.5)
        }
        return ev
    }
}

/// [zerolag] Opens a menu, walks it with the arrow keys like a user scrolling through it (every item, into every
/// submenu up to `perMenu` items deep, which scrolls the long ones), then closes it with Esc. Never presses Return:
/// no menu action runs. Measures: open (input → menu tracking → first presented frame), every highlight move (key →
/// `highlightedItem` changed), submenu opens, close.
@MainActor
final class ZLMenuScript {
    let driver: ZLDriver
    var perMenu = 70
    var maxKeys = 260
    var keyGap = 0.022
    private(set) var openMs: Double?
    private(set) var openFrameMs: Double?
    private(set) var highlight: [Double] = []
    private(set) var submenuOpen: [Double] = []
    private(set) var closeMs: Double?
    private(set) var timeouts = 0
    private(set) var done = false
    private(set) var opened = false
    private(set) var items = 0
    private var trigger = 0.0
    private var stack: [NSMenu] = []
    private var steps: [ObjectIdentifier: Int] = [:]
    private var visited: Set<ObjectIdentifier> = []
    private var keys = 0
    private var pendingKey: (at: Double, kind: Int, menu: NSMenu, prev: NSMenuItem?)?
    /// Submenus opened by the keyboard: macOS doesn't post didBeginTracking for them, so they are followed here.
    private var subOpenedBy: [ObjectIdentifier: NSMenuItem] = [:]   // kind 0 move, 1 open sub, 2 close sub, 3 esc
    private var lastKey = 0.0
    private var tokens: [NSObjectProtocol] = []
    private var escAt = 0.0

    static let debug = ProcessInfo.processInfo.environment["SUMMIT_ZEROLAG_DEBUG"] != nil
    var keyCount: Int { keys }
    init(driver: ZLDriver) {
        self.driver = driver
        let nc = NotificationCenter.default
        tokens.append(nc.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { [weak self] n in
            MainActor.assumeIsolated { self?.began(n.object as? NSMenu) }
        })
        tokens.append(nc.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: nil) { [weak self] n in
            MainActor.assumeIsolated { self?.ended(n.object as? NSMenu) }
        })
    }
    func stop() { for t in tokens { NotificationCenter.default.removeObserver(t) }; tokens = []; driver.onTick = nil }

    /// Arm: `events` open the menu (a click); the script runs from the driver's tick until the menu closed.
    func run(_ events: [(Double, () -> NSEvent?)]) {
        trigger = CACurrentMediaTime()
        driver.schedule(events)
        driver.onTick = { [weak self] in self?.tick() }
    }

    private func began(_ m: NSMenu?) {
        guard let m, !done, !stack.contains(where: { $0 === m }) else { return }
        let now = CACurrentMediaTime()
        if stack.isEmpty {
            opened = true
            openMs = (now - trigger) * 1000
            items = m.items.count
        } else if let p = pendingKey, p.kind == 1 {
            submenuOpen.append((now - p.at) * 1000)
            driver.probe.input(post: p.at)
            pendingKey = nil
        }
        stack.append(m)
    }

    private func ended(_ m: NSMenu?) {
        guard let m, let i = stack.lastIndex(where: { $0 === m }) else { return }
        let now = CACurrentMediaTime()
        stack.removeSubrange(i...)
        if let p = pendingKey, p.kind == 2 { highlight.append((now - p.at) * 1000); pendingKey = nil }
        if stack.isEmpty {
            if escAt > 0 { closeMs = (now - escAt) * 1000 }
            finish()
        }
    }

    private func finish() {
        done = true
        driver.onTick = nil
    }

    private func press(_ k: (code: UInt16, ch: String), kind: Int, menu: NSMenu) {
        let now = CACurrentMediaTime()
        guard let e = driver.key(.keyDown, k) else { return }
        pendingKey = (now, kind, menu, menu.highlightedItem)
        lastKey = now
        UIQAMenuWatchdog.touch()   // the walk's keys count as activity
        keys += 1
        if Self.debug { print("[zerolag-menu] key \(kind) depth \(stack.count) items \(menu.items.count) hl \(menu.highlightedItem?.title ?? "-")") }
        NSApp.postEvent(e, atStart: false)
        if let u = driver.key(.keyUp, k) { NSApp.postEvent(u, atStart: false) }
        if kind == 3 { escAt = now }
        if kind == 2 {   // ← closes the submenu; AppKit leaves its highlightedItem set, so follow it here (the next ↓ is timed)
            if let i = stack.lastIndex(where: { $0 === menu }) { stack.removeSubrange(i...) }
            pendingKey = nil
        }
    }

    private func tick() {
        let now = CACurrentMediaTime()
        if openFrameMs == nil, opened, let f = driver.probe.firstPresented(after: trigger + (openMs ?? 0) / 1000) {
            openFrameMs = (f - trigger) * 1000
        }
        if !opened {
            if now - trigger > 2.0 { finish() }   // never opened (no menu there)
            return
        }
        if let p = pendingKey {
            switch p.kind {
            case 0:
                if p.menu.highlightedItem !== p.prev {
                    highlight.append((now - p.at) * 1000)
                    driver.probe.input(post: p.at)
                    pendingKey = nil
                }
            case 3:
                if now - p.at > 0.25, !stack.isEmpty, let m = stack.first {   // Esc again (one closes one level on some menus)
                    press(ZLDriver.escape, kind: 3, menu: m)
                }
                return
            case 1:   // submenu open: its first item highlighted (or a tracking notification, handled in began)
                if let sub = p.prev?.submenu, sub.highlightedItem != nil {
                    submenuOpen.append((now - p.at) * 1000)
                    driver.probe.input(post: p.at)
                    stack.append(sub)
                    pendingKey = nil
                }
            case 2:   // submenu closed: nothing highlighted in it any more, its parent item highlighted again
                if p.menu.highlightedItem == nil {
                    highlight.append((now - p.at) * 1000)
                    driver.probe.input(post: p.at)
                    if let i = stack.lastIndex(where: { $0 === p.menu }) { stack.removeSubrange(i...) }
                    pendingKey = nil
                }
            default: break
            }
            if let p = pendingKey, now - p.at > 0.25 {   // no visible reaction in 250 ms (e.g. at the end of a menu)
                if p.kind == 0, p.menu.highlightedItem === p.prev { /* didn't move: end of a menu */ } else { timeouts += 1 }
                pendingKey = nil
            }
            if pendingKey != nil { return }
        }
        if let r = stack.first { items = max(items, r.items.count) }
        guard now - lastKey >= keyGap, let m = stack.last else { return }
        if keys >= maxKeys { press(ZLDriver.escape, kind: 3, menu: stack[0]); return }
        let id = ObjectIdentifier(m)
        let n = steps[id, default: 0]
        if let h = m.highlightedItem, h.hasSubmenu, h.isEnabled, !visited.contains(ObjectIdentifier(h)), stack.count < 4 {
            visited.insert(ObjectIdentifier(h))
            press(ZLDriver.right, kind: 1, menu: m)
            return
        }
        let limit = min(perMenu, m.items.filter { !$0.isSeparatorItem && !$0.isHidden }.count + 1)
        if n < limit {
            steps[id] = n + 1
            press(ZLDriver.down, kind: 0, menu: m)
        } else if stack.count > 1 {
            press(ZLDriver.left, kind: 2, menu: m)
        } else {
            press(ZLDriver.escape, kind: 3, menu: m)
        }
    }
}

