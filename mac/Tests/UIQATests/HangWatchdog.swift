import Darwin
import Foundation
import QuartzCore

/// [perflib] Main-thread hang detector for UI QA (and anything else that wants one).
///
/// A main run-loop timer beats every `period`; a watchdog thread watches the beats. While the main thread misses them
/// for longer than `threshold`, the watchdog suspends it once, reads its registers and walks its frame pointers (no
/// allocation while it is suspended: a fixed buffer), resumes it, and symbolicates afterwards. When the beats resume,
/// the stall (its length, the step label the test set, the stack captured mid-stall) is recorded.
///
/// ```swift
/// let dog = MainHangWatchdog(threshold: 0.050)   // create on the main thread
/// dog.start()
/// dog.label = "Library › filter typing"
/// … drive the UI …
/// dog.stop()
/// #expect(dog.stalls.isEmpty, "\(dog.report())")
/// ```
///
/// What counts: any time the main run loop isn't turning, i.e. SwiftUI updates, layout, drawing, synchronous work in an
/// event or timer handler. Test code that runs on the main actor between pumps counts too: arm around UI steps, not
/// around fixture building (`paused`).
final class MainHangWatchdog: @unchecked Sendable {
    struct Stall: CustomStringConvertible {
        var ms: Double
        /// CPU time the main thread itself burned during the stall (ms): wall time minus being preempted. On a
        /// loaded machine (other builds, Spotlight) wall time inflates 2–3×; this doesn't, so gates use it.
        var cpuMs: Double = 0
        var label: String
        var stack: [String]
        /// A frame in the app's own code (the test binary links everything statically, so go by Swift module, and
        /// skip the test's own closures).
        static func isApp(_ frame: String) -> Bool {
            ["Summit.", "SummitUI.", "SummitKit.", "SummitCoreKit.", "PerformEngine.", "perform_", "summit_"].contains { frame.contains($0) }
                && !frame.contains("UIQATests.")
        }
        var description: String {
            // The top frames, then the app's own frames below them (where the fix goes).
            let own = stack.dropFirst(4).filter(Self.isApp).prefix(14)
            // [aklib] `SUMMIT_HANG_FULLSTACK=1`: every frame (a stall with no app frame in it: SwiftUI / AppKit).
            if ProcessInfo.processInfo.environment["SUMMIT_HANG_FULLSTACK"] != nil {
                return String(format: "%.0f ms stall (%.0f ms main-thread CPU) in “%@”\n", ms, cpuMs, label)
                    + (Array(stack.prefix(12)) + ["    …"] + Array(stack.suffix(70))).map { "    " + $0 }.joined(separator: "\n")
            }
            return String(format: "%.0f ms stall (%.0f ms main-thread CPU) in “%@”\n", ms, cpuMs, label)
                + (Array(stack.prefix(4)) + ["    …"] + own).map { "    " + $0 }.joined(separator: "\n")
        }
    }

    let threshold: Double
    let period: Double
    private let lock = NSLock()
    private var _label = ""
    private var _stalls: [Stall] = []
    private var _paused = false
    private var _longest: (Double, String) = (0, "")
    private var running = false
    private var thread: Thread?
    private let mainPort: mach_port_t
    private let mainStackLo: UInt, mainStackHi: UInt
    private let frames = UnsafeMutablePointer<UInt>.allocate(capacity: 128)

    /// [aklower] Passive: no heartbeat timer (a run-loop wake-up every `period`: 4 extra passes a frame at 2 ms); the
    /// main run loop's own activity is the beat (an observer on every pass, common modes), and a main thread asleep
    /// in its run loop is never stalled. ZeroLag uses it so the harness doesn't add work to the frames it measures.
    let passive: Bool
    private var observer: CFRunLoopObserver?
    private var _sleeping = false

    /// Create on the main thread.
    init(threshold: Double = 0.050, period: Double = 0.005, passive: Bool = false) {
        precondition(Thread.isMainThread)
        self.threshold = threshold
        self.period = period
        self.passive = passive
        mainPort = mach_thread_self()
        let me = pthread_self()
        let hi = UInt(bitPattern: pthread_get_stackaddr_np(me))
        mainStackHi = hi
        mainStackLo = hi - UInt(pthread_get_stacksize_np(me))
    }

    deinit { frames.deallocate() }

    /// What the UI is doing now (named in a stall's report).
    var label: String {
        get { lock.withLock { _label } }
        set { lock.withLock { _label = newValue } }
    }
    /// While paused, stalls aren't recorded (fixture building, deliberate one-off work with its own budget).
    var paused: Bool {
        get { lock.withLock { _paused } }
        set { lock.withLock { _paused = newValue } }
    }
    var stalls: [Stall] { lock.withLock { _stalls } }
    /// The longest main-queue latency seen while armed (ms) and its label, stall or not.
    var longest: (ms: Double, label: String) { lock.withLock { (_longest.0 * 1000, _longest.1) } }
    func reset() { lock.withLock { _stalls = []; _longest = (0, "") } }

    func report() -> String { stalls.map(\.description).joined(separator: "\n") }

    func start() {
        guard !running else { return }
        running = true
        beat()
        if passive {
            let o = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.allActivities.rawValue, true, 0) { [weak self] _, a in
                guard let self else { return }
                let now = CACurrentMediaTime()
                self.lock.withLock {
                    self.lastBeat = now
                    if a == .beforeWaiting { self._sleeping = true } else if a == .afterWaiting { self._sleeping = false }
                }
            }
            observer = o
            CFRunLoopAddObserver(CFRunLoopGetMain(), o, .commonModes)
        }
        // The heartbeat: a main run-loop timer in the common modes. A timer (not a main-queue ping) because a test (or
        // a modal loop) that pumps the run loop from inside a main-queue job never drains the main queue, but it does
        // fire timers.
        if !passive {
            let t = Timer(timeInterval: period, repeats: true) { [weak self] _ in self?.beat() }
            RunLoop.main.add(t, forMode: .common)
            heartbeat = t
        }
        let me = self   // strong: the thread keeps the watchdog alive until it has seen `running` go false
        let th = Thread { me.loop() }
        th.qualityOfService = .userInteractive
        th.name = "summit.hang-watchdog"
        thread = th
        th.start()
    }

    func stop() {
        guard running else { return }
        heartbeat?.invalidate()
        heartbeat = nil
        if let o = observer { CFRunLoopRemoveObserver(CFRunLoopGetMain(), o, .commonModes); observer = nil }
        running = false
        thread = nil
        Thread.sleep(forTimeInterval: 0.01)
    }

    private var heartbeat: Timer?
    private var cpuAtBeat = 0.0
    /// The main thread's user + system CPU time (s).
    private func mainCPU() -> Double {
        var info = thread_basic_info()
        var count = mach_msg_type_number_t(MemoryLayout<thread_basic_info>.size / MemoryLayout<natural_t>.size)
        let kr = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { thread_info(mainPort, thread_flavor_t(THREAD_BASIC_INFO), $0, &count) }
        }
        guard kr == KERN_SUCCESS else { return 0 }
        func s(_ t: time_value_t) -> Double { Double(t.seconds) + Double(t.microseconds) / 1e6 }
        return s(info.user_time) + s(info.system_time)
    }
    private var lastBeat = 0.0
    private func beat() { let now = CACurrentMediaTime(); lock.withLock { lastBeat = now } }

    private func loop() {
        var captured: [UInt]? = nil
        var labelAtCapture = ""
        var gapStart = 0.0
        var pausedAtCapture = false
        while running {
            Thread.sleep(forTimeInterval: 0.002)
            let now = CACurrentMediaTime()
            let (last, isPaused, asleep) = lock.withLock { (lastBeat, _paused, _sleeping) }
            let gap = asleep ? 0 : now - last   // passive: asleep in the run loop = not stalled
            let cpu = mainCPU()
            // The CPU reading at the last on-time beat (not the one that ends a stall: that one is the stall's end).
            if gap <= period * 2, captured == nil { cpuAtBeat = cpu }
            if gap > period + threshold {
                if captured == nil {   // stalled: grab the main thread's stack once, mid-stall
                    gapStart = last
                    labelAtCapture = label
                    pausedAtCapture = isPaused
                    captured = isPaused ? [] : captureMainStack()
                }
                continue
            }
            if let stack = captured, gapStart > 0 {
                // The stall ended at the first beat after it.
                lock.withLock {
                    let ms = (last - gapStart - period) * 1000
                    if !pausedAtCapture, !_paused {
                        if ms > _longest.0 * 1000 { _longest = (ms / 1000, labelAtCapture) }
                        if ms > threshold * 1000 {
                            _stalls.append(Stall(ms: ms, cpuMs: (cpu - cpuAtBeat) * 1000, label: labelAtCapture, stack: stack.map(Self.symbol)))
                        }
                    }
                }
                captured = nil; gapStart = 0
            } else if !isPaused, gap > period * 2 {
                lock.withLock { if gap - period > _longest.0 { _longest = (gap - period, _label) } }
            }
        }
    }

    /// Suspend the main thread, read pc / lr / fp and walk the frame-pointer chain into the preallocated buffer.
    private func captureMainStack() -> [UInt] {
        #if arch(arm64)
        var state = arm_thread_state64_t()
        var count = mach_msg_type_number_t(MemoryLayout<arm_thread_state64_t>.size / MemoryLayout<natural_t>.size)
        guard thread_suspend(mainPort) == KERN_SUCCESS else { return [] }
        var n = 0
        let kr = withUnsafeMutablePointer(to: &state) {
            $0.withMemoryRebound(to: natural_t.self, capacity: Int(count)) { thread_get_state(mainPort, 6 /* ARM_THREAD_STATE64 */, $0, &count) }
        }
        if kr == KERN_SUCCESS {
            let strip: (UInt64) -> UInt = { UInt($0 & 0x0000_000F_FFFF_FFFF) }   // pointer-auth bits off
            frames[n] = strip(state.__pc); n += 1
            frames[n] = strip(state.__lr); n += 1
            var fp = UInt(state.__fp)
            while n < 128, fp >= mainStackLo, fp < mainStackHi, fp & 7 == 0 {
                let p = UnsafePointer<UInt>(bitPattern: fp)!
                let next = p[0], ret = p[1]
                if ret == 0 { break }
                frames[n] = strip(UInt64(ret)); n += 1
                if next <= fp { break }
                fp = next
            }
        }
        thread_resume(mainPort)
        return Array(UnsafeBufferPointer(start: frames, count: n))
        #else
        return []
        #endif
    }

    private typealias Demangle = @convention(c) (UnsafePointer<CChar>?, Int, UnsafeMutablePointer<CChar>?, UnsafeMutablePointer<Int>?, UInt32) -> UnsafeMutablePointer<CChar>?
    private static let demangle: Demangle? = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "swift_demangle").map { unsafeBitCast($0, to: Demangle.self) }

    static func symbol(_ addr: UInt) -> String {
        var info = Dl_info()
        guard dladdr(UnsafeRawPointer(bitPattern: addr), &info) != 0, let s = info.dli_sname else { return String(format: "0x%lx", addr) }
        let image = info.dli_fname.map { (String(cString: $0) as NSString).lastPathComponent } ?? "?"
        var name = String(cString: s)
        if let d = demangle, let out = d(s, strlen(s), nil, nil, 0) { name = String(cString: out); free(out) }
        if name.count > 220 { name = String(name.prefix(220)) + "…" }
        return "\(image)  \(name)"
    }
}
