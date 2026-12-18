import AppKit
import QuartzCore

/// Calls `onFrame` on the main thread once per display refresh (60–120 Hz, following the screen
/// the view is on) with the latest engine snapshot and the time the frame will be shown.
///
/// Use `frame.deck(i).position(at: targetTime)` for playheads and scrolling waveforms: positions
/// are extrapolated from when the audio thread published them to when this frame hits the glass,
/// so motion is smooth even though the audio thread updates every ~5 ms.
///
/// ```swift
/// let driver = FrameDriver(engine: engine, view: hostView) { frame, t in
///     model.frame = frame; model.time = t
/// }
/// driver.start()   // stop() when the Perform screen goes away
/// ```
@MainActor
public final class FrameDriver: NSObject {
    public typealias Callback = @MainActor (EngineFrame, _ targetTime: Double) -> Void

    private let engine: Engine
    private weak var view: NSView?
    private let onFrame: Callback
    private var link: CADisplayLink?
    /// Seq of the last snapshot handed out; frames where the audio thread had nothing new still
    /// fire (positions keep moving by extrapolation).
    public private(set) var lastSeq: UInt64 = 0
    /// Frames delivered since `start()`.
    public private(set) var frameCount = 0
    /// Display refresh interval of the last frame, seconds (1/120 on ProMotion).
    public private(set) var frameInterval: Double = 1.0 / 60

    /// `view`: the view whose screen drives the refresh rate (nil = the main screen).
    public init(engine: Engine, view: NSView?, onFrame: @escaping Callback) {
        self.engine = engine
        self.view = view
        self.onFrame = onFrame
        super.init()
    }

    public var isRunning: Bool { link != nil || timer != nil }

    /// Drive frames from a 60 Hz timer instead of the display (UI tests: their window is hidden, and a hidden
    /// window's display link doesn't fire).
    public nonisolated(unsafe) static var useTimer = false
    private var timer: Timer?

    public func start() {
        guard link == nil, timer == nil else { return }
        if Self.useTimer {
            let t = Timer(timeInterval: 1.0 / 60, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.timerTick() }
            }
            RunLoop.main.add(t, forMode: .common)
            timer = t
            frameCount = 0
            return
        }
        let l: CADisplayLink?
        if let view {
            l = view.displayLink(target: self, selector: #selector(tick(_:)))
        } else {
            l = NSScreen.main?.displayLink(target: self, selector: #selector(tick(_:)))
        }
        guard let l else { return }
        l.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
        l.add(to: .main, forMode: .common)
        link = l
        frameCount = 0
    }

    public func stop() {
        link?.invalidate()
        link = nil
        timer?.invalidate()
        timer = nil
    }

    private func timerTick() {
        let f = engine.snapshot()
        lastSeq = f.seq
        frameCount += 1
        frameInterval = 1.0 / 60
        onFrame(f, CACurrentMediaTime() + frameInterval)
    }

    @objc private func tick(_ link: CADisplayLink) {
        let f = engine.snapshot()
        lastSeq = f.seq
        frameCount += 1
        frameInterval = link.targetTimestamp - link.timestamp
        onFrame(f, link.targetTimestamp)
    }
}
