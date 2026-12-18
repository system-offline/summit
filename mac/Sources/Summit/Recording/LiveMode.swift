import AppKit
import IOKit.pwr_mgt
import Observation
import PerformEngine
import SummitCoreKit
import SummitKit

/// Live mode: everything that could steal time from the decks and lights during a gig is paused, the Mac stays awake,
/// and a clear LIVE indicator shows. Off restores exactly what was running before.
///
/// Thread priorities: the audio callback is CoreAudio's real-time thread and the lighting renderer a user-interactive
/// QoS thread (both set in Rust at start, independent of this toggle and of the main thread).
@MainActor @Observable
final class LiveMode {
    static let shared = LiveMode()

    private(set) var isOn = false
    /// What was paused (shown in the "why" popover).
    private(set) var paused: [String] = []

    @ObservationIgnored private var assertion: IOPMAssertionID = 0
    @ObservationIgnored private var activity: NSObjectProtocol?
    @ObservationIgnored private var wasAnalysing = false
    @ObservationIgnored private var wasWatching = false
    @ObservationIgnored private var bridgeWasRunning = false
    @ObservationIgnored weak var core: CoreModel?
    @ObservationIgnored weak var bridge: HelperBridge?
    @ObservationIgnored weak var toasts: ToastCenter?

    func attach(core: CoreModel?, bridge: HelperBridge?, toasts: ToastCenter?) {
        self.core = core
        self.bridge = bridge
        self.toasts = toasts
    }

    func toggle() { set(!isOn) }

    func set(_ on: Bool, announce: Bool = true) {
        guard on != isOn else { return }
        if on { enter() } else { exit() }
        isOn = on
        UserDefaults.standard.set(on, forKey: "live.on")
        if announce { toasts?.show(on ? RecS.liveOn : RecS.liveOff) }
        SessionGuard.shared.saveSoon()
    }

    private func enter() {
        var p: [String] = []
        // Mac awake: display + system idle sleep, no App Nap, no timer coalescing.
        var id: IOPMAssertionID = 0
        if IOPMAssertionCreateWithName(kIOPMAssertionTypePreventUserIdleDisplaySleep as CFString,
                                       IOPMAssertionLevel(kIOPMAssertionLevelOn), "Summit Live mode" as CFString, &id) == kIOReturnSuccess {
            assertion = id
            p.append("sleep")
        }
        activity = ProcessInfo.processInfo.beginActivity(
            options: [.userInitiated, .latencyCritical, .idleDisplaySleepDisabled, .idleSystemSleepDisabled],
            reason: "Summit Live mode")
        // Library: folder watching and background analysis (perform/core).
        if let c = core?.core {
            wasAnalysing = core?.analysisRunning ?? false
            wasWatching = true
            Task.detached(priority: .utility) {
                try? c.stopAnalysis()
                try? c.stopWatching()
            }
            p.append("analysis")
            p.append("watch")
        }
        // Phone / helper sync.
        if let b = bridge {
            b.stop()
            bridgeWasRunning = true
            p.append("sync")
        }
        // Stems: batch separation waits (deck-requested jobs still run).
        Stems.setPaused(true)
        p.append("stems")
        paused = p
    }

    private func exit() {
        if assertion != 0 { IOPMAssertionRelease(assertion); assertion = 0 }
        if let a = activity { ProcessInfo.processInfo.endActivity(a); activity = nil }
        if let c = core?.core {
            let analyse = wasAnalysing, watch = wasWatching
            let workers = core?.analysisWorkers ?? 2
            Task.detached(priority: .utility) {
                if watch { try? c.startWatching() }
                if analyse { try? c.startAnalysis(workers: workers) }
            }
        }
        if bridgeWasRunning { bridge?.start(); bridgeWasRunning = false }
        Stems.setPaused(false)
        paused = []
    }
}
