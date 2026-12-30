import AppKit
import PerformEngine

/// [swperf] The mouse as a hand on the platter: grabbing a playing deck's zoomed waveform uses the engine's own jog touch
/// and scratch (what the controller's jog wheel sends), so holding still holds the music and letting go plays on from
/// there. However the grab ends (mouse up, Esc, the window or app losing focus, the view leaving the window, a mouse-up
/// that never arrived), the touch is released.
@MainActor final class PerformWaveGrab {
    /// The engine's scratch scale (deck.rs JOG_SECONDS_PER_REV / JOG_TICKS_PER_REV).
    static let secondsPerTick = 1.8 / 248
    /// Whether the left button is down (tests replace it: their events don't press a real button).
    static var buttonDown: () -> Bool = {
        ProcessInfo.processInfo.environment["SUMMIT_UIQA"] != nil ? true : NSEvent.pressedMouseButtons & 1 != 0
    }

    private(set) var deck: Int?
    private var sent = 0.0
    private weak var engine: Engine?
    private var tokens: [NSObjectProtocol] = []
    private var keys: Any?
    private var watchdog: Timer?
    private let onLost: () -> Void

    /// `onLost`: the grab ended without a mouse-up (the view resets its drag and cursor).
    init(onLost: @escaping () -> Void) { self.onLost = onLost }

    /// Touch the platter; false if the engine refused (the caller tries again on the next event).
    @discardableResult
    func begin(_ d: Int, engine e: Engine) -> Bool {
        guard deck == nil, e.trySend(.jogTouch(deck: d, down: true)) else { return deck != nil }
        deck = d; engine = e; sent = 0
        let nc = NotificationCenter.default
        for n in [NSWindow.didResignKeyNotification, NSApplication.didResignActiveNotification, NSApplication.willTerminateNotification] {
            tokens.append(nc.addObserver(forName: n, object: nil, queue: nil) { [weak self] _ in MainActor.assumeIsolated { self?.lose() } })
        }
        keys = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] ev in
            guard ev.keyCode == 53 else { return ev }
            MainActor.assumeIsolated { self?.lose() }
            return nil
        }
        let t = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in // ADR-0003
            MainActor.assumeIsolated { if !Self.buttonDown() { self?.lose() } }
        }
        RunLoop.main.add(t, forMode: .common)
        watchdog = t
        return true
    }

    /// The hand has moved the music by `seconds` since the grab (positive = forward).
    func move(to seconds: Double) {
        guard let d = deck, seconds.isFinite, seconds != sent else { return }
        if engine?.trySend(.jog(deck: d, delta: (seconds - sent) / Self.secondsPerTick, mode: .scratch)) == true { sent = seconds }
    }

    func end() {
        guard let d = deck else { return }
        deck = nil
        tokens.forEach(NotificationCenter.default.removeObserver); tokens = []
        if let keys { NSEvent.removeMonitor(keys) }
        keys = nil
        watchdog?.invalidate(); watchdog = nil
        Self.release(d, engine, tries: 40)
    }

    func lose() {
        guard deck != nil else { return }
        end()
        onLost()
    }

    /// A refused release (command queue full) is sent again until it lands: a deck never stays held.
    private static func release(_ d: Int, _ e: Engine?, tries: Int) {
        guard let e, !e.trySend(.jogTouch(deck: d, down: false)), tries > 0 else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(25)) { release(d, e, tries: tries - 1) } // ADR-0003
    }
}
