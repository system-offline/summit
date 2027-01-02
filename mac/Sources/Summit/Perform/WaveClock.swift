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
/// The main thread still owns what to draw (cues, loops, grid, zoom, colours): it `post`s the lanes when that changes, and
/// otherwise a few times a second; the clock only fills in the playheads. [swcpu] All zoomed lanes are one picture
/// (`PerformWaveLanesView`): one drawable, command buffer and present per refresh. The clock draws while any deck plays
/// (not scratching) and the main thread fed it within `staleAfter` (a hidden or closed Perform stops feeding, so it stops
/// drawing within a second, while a long main-thread stall doesn't); otherwise the main thread draws. Not used in the
/// hidden-window test harness (`FrameDriver.useTimer`) or snapshots.
final class PerformWaveClock: NSObject, @unchecked Sendable {
    static let shared = PerformWaveClock()
    static let staleAfter = 1.0

    /// `SUMMIT_WAVECLOCK=0`: the main thread draws every frame (the old path; before/after measurements).
    static let off = ProcessInfo.processInfo.environment["SUMMIT_WAVECLOCK"] == "0"
    @MainActor var enabled: Bool { !Self.off && !FrameDriver.useTimer && !PerformModel.isSnapshot && PerformWaveRenderer.shared != nil }

    /// The picture: its lanes, top to bottom; `live` ones get their playhead here.
    struct Picture {
        weak var engine: Engine?
        var layer: CAMetalLayer
        var state: WaveRenderState
        var lanes: [WaveLane]
        var size: CGSize
        var fedAt = 0.0
    }

    private let lock = NSLock()
    private var picture: Picture?
    private var link: CADisplayLink?          // main thread (created there, runs on the clock thread)
    @MainActor private weak var linkView: NSView?
    @MainActor private weak var lastScreen: NSScreen?
    private var paused = false                // under `lock`
    private var runLoop: CFRunLoop?
    private let ready = DispatchSemaphore(value: 0)
    // Clock thread only.
    private var smoothers = Array(repeating: PlayheadSmoother(), count: 8)
    private var work: [WaveLane] = []
    /// Frames drawn by the clock (tests).
    private(set) var frames = 0
    /// Whether the clock currently holds an active picture (tests).
    var isActiveForTesting: Bool { lock.lock(); defer { lock.unlock() }; return picture != nil && !paused }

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

    /// Main thread: what to draw (the playheads are filled in by the clock).
    @MainActor
    func post(view: NSView, _ p: Picture) {
        var p = p
        p.fedAt = CACurrentMediaTime()
        lock.lock()
        let wasInactive = (picture == nil || paused)
        picture = p
        paused = false
        lock.unlock()
        let screen = view.window?.screen
        if link == nil || linkView !== view || linkView?.window == nil || lastScreen !== screen {
            // The first link, or its view left/changed windows/displays.
            let old = link
            let l = view.displayLink(target: self, selector: #selector(tick(_:)))
            l.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
            link = l
            linkView = view
            lastScreen = screen
            nonisolated(unsafe) let (nl, ol) = (l, old)
            onClock { ol?.invalidate(); nl.add(to: .current, forMode: .default) }
            RuntimeWatchdog.shared.noteDisplayLinkActive("waveclock", active: true)
        } else if wasInactive, let l = link {
            nonisolated(unsafe) let l = l
            onClock { l.isPaused = false }
            RuntimeWatchdog.shared.noteDisplayLinkActive("waveclock", active: true)
        }
    }

    private func onClock(_ body: @escaping () -> Void) {
        CFRunLoopPerformBlock(runLoop, CFRunLoopMode.defaultMode.rawValue, body)
        CFRunLoopWakeUp(runLoop)
    }

    /// Main thread: nothing new to draw, still showing.
    @MainActor
    func keepAlive() {
        lock.lock()
        picture?.fedAt = CACurrentMediaTime()
        lock.unlock()
    }

    /// Main thread: pause immediately so occluded/hidden windows never wedge the watchdog.
    @MainActor
    func release() {
        lock.lock()
        picture = nil
        paused = true
        lock.unlock()
        if let l = link {
            nonisolated(unsafe) let l = l
            onClock { l.isPaused = true }
        }
        RuntimeWatchdog.shared.noteDisplayLinkActive("waveclock", active: false)
    }

    @objc private func tick(_ l: CADisplayLink) {
        let t = l.targetTimestamp
        let now = CACurrentMediaTime()
        RuntimeWatchdog.shared.noteDisplayLinkFrame("waveclock", now: now)
        lock.lock()
        let p = picture
        lock.unlock()
        guard let r = PerformWaveRenderer.shared, let p, now - p.fedAt < Self.staleAfter, let e = p.engine else {
            // Nothing to draw: no wake-ups until the main thread posts again (it unpauses on the clock thread).
            var pausedNow = false
            lock.lock()
            if picture.map({ now - $0.fedAt >= Self.staleAfter || $0.engine == nil }) ?? true {
                paused = true; l.isPaused = true; pausedNow = true
            }
            lock.unlock()
            if pausedNow { RuntimeWatchdog.shared.noteDisplayLinkActive("waveclock", active: false, now: now) }
            return
        }
        let f = e.snapshot()
        let trace = PerformWaveTrace.active, stats = PerformWaveStats.active
        work.removeAll(keepingCapacity: true)
        var moving = false
        for var lane in p.lanes {
            let d = lane.input.deck
            if d >= 0, d < smoothers.count {
                let df = f.deck(d)
                if df.isPlaying, !df.scratching {
                    lane.input.ph = smoothers[d].position(df, at: t)
                    lane.version = 0
                    moving = true
                }
            }
            work.append(lane)
        }
        guard moving, !p.state.takeLeaveOut() else { return }
        if p.state.inflight.wait(timeout: .now()) == .timedOut {
            RuntimeWatchdog.shared.noteWaveInflightSkip(now: now)
            stats?.skip()
            if let trace { for l in work where l.version == 0 { trace.skip(l.input.deck) } }
            return
        }
        frames += 1
        PerformWaveLanesView.submit(r, layer: p.layer, state: p.state, lanes: work, size: p.size, target: t,
                                    raw: trace == nil ? [] : work.map { f.deck($0.input.deck).position(at: t) }, stats: stats, trace: trace)
    }
}
