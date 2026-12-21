import AppKit
import Metal
import PerformEngine
import QuartzCore

/// [wavesmooth] The scrolling waveforms' own frame clock: a display link on a thread of its own that draws every playing
/// zoomed lane at the display's rate (120 Hz on ProMotion), with the playhead read straight from the engine snapshot
/// (lock-free) and smoothed here for the frame's target time.
///
/// Why: measured in a visible window on the built-in display (`WaveSmoothTests`), the playhead itself is smooth (engine
/// position vs ideal 0.005 px rms, smoother vs engine 0.01 ms), but every frame used to be produced by the main thread's
/// display link: any main run-loop pass longer than a refresh (SwiftUI updates, a click, a slider) left the previous
/// frame on the glass for 2–3 refreshes and shifted the presentation latency, which is the stutter. Off the main thread
/// a busy main thread no longer costs a waveform frame.
///
/// The main thread still owns what to draw (cues, loops, grid, zoom, colours): each of its frames `post`s the lane's
/// input (cheap: a struct copy); the clock only fills in the playhead. A lane is drawn here while its deck plays (not
/// scratching) and the main thread fed it within `staleAfter` (a hidden or closed Perform stops feeding, so it stops
/// drawing within a second, while a long main-thread stall doesn't); otherwise the main thread draws it as before. Not used in the hidden-window test harness
/// (`FrameDriver.useTimer`) or snapshots.
final class PerformWaveClock: NSObject, @unchecked Sendable {
    static let shared = PerformWaveClock()
    static let staleAfter = 1.0

    /// `SUMMIT_WAVECLOCK=0`: the main thread draws every frame (the old path; before/after measurements).
    static let off = ProcessInfo.processInfo.environment["SUMMIT_WAVECLOCK"] == "0"
    @MainActor var enabled: Bool { !Self.off && !FrameDriver.useTimer && !PerformModel.isSnapshot && PerformWaveRenderer.shared != nil }

    private struct Lane {
        weak var engine: Engine?
        var layer: CAMetalLayer
        var state: WaveRenderState
        var input: WaveInput
        var size: CGSize
        var fedAt: Double
    }

    private let lock = NSLock()
    private var lanes: [ObjectIdentifier: Lane] = [:]
    private var link: CADisplayLink?          // main thread (created there, runs on the clock thread)
    @MainActor private weak var linkView: NSView?
    private var paused = false                // under `lock`
    private var runLoop: CFRunLoop?
    private let ready = DispatchSemaphore(value: 0)
    // Clock thread only.
    private var smoothers = Array(repeating: PlayheadSmoother(), count: 8)
    private var work: [Lane] = []
    /// Frames drawn by the clock (tests).
    private(set) var frames = 0

    private override init() {
        super.init()
        let t = Thread { [unowned self] in
            self.runLoop = CFRunLoopGetCurrent()
            // A run loop without a source returns at once: keep a port in it.
            RunLoop.current.add(NSMachPort(), forMode: .default)
            self.ready.signal()
            while true { RunLoop.current.run(mode: .default, before: .distantFuture) }
        }
        t.name = "perform.waveclock"
        t.qualityOfService = .userInteractive
        t.start()
        ready.wait()
    }

    /// Main thread, once per frame per playing zoomed lane: what to draw (the playhead is filled in by the clock).
    @MainActor
    func post(id: ObjectIdentifier, view: NSView, engine: Engine, layer: CAMetalLayer, state: WaveRenderState, input: WaveInput, size: CGSize) {
        let now = CACurrentMediaTime()
        lock.lock()
        lanes[id] = Lane(engine: engine, layer: layer, state: state, input: input, size: size, fedAt: now)
        let wake = paused
        paused = false
        lock.unlock()
        if link == nil || linkView?.window == nil {
            // The first link, or its view left the window (the link follows the view's display, and dies with it).
            let old = link
            let l = view.displayLink(target: self, selector: #selector(tick(_:)))
            l.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
            link = l
            linkView = view
            nonisolated(unsafe) let (nl, ol) = (l, old)
            onClock { ol?.invalidate(); nl.add(to: .current, forMode: .default) }
        } else if wake, let l = link {
            nonisolated(unsafe) let l = l
            onClock { l.isPaused = false }
        }
    }

    private func onClock(_ body: @escaping () -> Void) {
        CFRunLoopPerformBlock(runLoop, CFRunLoopMode.defaultMode.rawValue, body)
        CFRunLoopWakeUp(runLoop)
    }

    /// Main thread: the lane is drawn by the main thread again (stopped, scratching) or left the window.
    @MainActor
    func release(_ id: ObjectIdentifier) {
        lock.lock()
        lanes[id] = nil
        lock.unlock()
    }

    @objc private func tick(_ l: CADisplayLink) {
        let t = l.targetTimestamp
        let now = CACurrentMediaTime()
        lock.lock()
        work.removeAll(keepingCapacity: true)
        for (_, lane) in lanes where now - lane.fedAt < Self.staleAfter { work.append(lane) }
        lock.unlock()
        guard let r = PerformWaveRenderer.shared, let e = work.first?.engine else {
            // Nothing to draw: no wake-ups until the main thread posts again (it unpauses on the clock thread).
            lock.lock()
            if lanes.values.allSatisfy({ now - $0.fedAt >= Self.staleAfter }) { paused = true; l.isPaused = true }
            lock.unlock()
            return
        }
        let f = e.snapshot()
        let trace = PerformWaveTrace.active
        let stats = PerformWaveStats.active
        var done: UInt64 = 0   // decks whose smoother already advanced this tick (bit mask)
        var pos = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
        for lane in work {
            let d = lane.input.deck
            guard d >= 0, d < smoothers.count else { continue }
            let df = f.deck(d)
            guard df.isPlaying, !df.scratching else { continue }
            let p: Double
            if done & (1 << d) != 0 {
                p = withUnsafeBytes(of: &pos) { $0.load(fromByteOffset: d * 8, as: Double.self) }
            } else {
                p = smoothers[d].position(df, at: t)
                withUnsafeMutableBytes(of: &pos) { $0.storeBytes(of: p, toByteOffset: d * 8, as: Double.self) }
                done |= 1 << d
            }
            if lane.state.inflight.wait(timeout: .now()) == .timedOut { stats?.skip(); trace?.skip(d); continue }
            var inp = lane.input
            inp.ph = p
            frames += 1
            PerformWaveView.submit(r, layer: lane.layer, state: lane.state, input: inp, size: lane.size, target: t,
                                   raw: trace == nil ? 0 : df.position(at: t), stats: stats, trace: trace)
        }
    }
}
