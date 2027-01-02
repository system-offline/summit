import AppKit
import IOKit.pwr_mgt
import Observation
import PerformEngine
import SummitCoreKit
import SummitKit
import SummitObjC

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
    @ObservationIgnored private var gateObserverID: UUID?
    @ObservationIgnored weak var core: CoreModel?
    @ObservationIgnored weak var toasts: ToastCenter?

    func attach(core: CoreModel?, toasts: ToastCenter?) {
        if let id = gateObserverID {
            LiveActivityGate.shared.removeObserver(id)
            gateObserverID = nil
        }
        self.core = core
        self.toasts = toasts
        gateObserverID = LiveActivityGate.shared.addObserver { [weak core] active in
            SummitVeilSetDrainPaused(active)
            if active {
                core?.cancelInFlightBackupIfNeeded()
            }
        }
    }

    func toggle() { set(!isOn) }

    func set(_ on: Bool, announce: Bool = true) {
        guard on != isOn else { return }
        if on { enter() } else { exit() }
        isOn = on
        UserDefaults.standard.set(on, forKey: "live.on")
        LiveActivityGate.shared.setLiveMode(on)
        if announce { toasts?.show(on ? RecS.liveOn : RecS.liveOff) }
        GigWatch.shared.liveChanged(on)   // [swshell] the pre-gig check once, then power and controller while live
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
            core?.liveGate.hold(c)
            p.append("analysis")
            p.append("watch")
        }
        // Stems: batch separation waits and active batch jobs cancel immediately (ADR-0014).
        Stems.setPaused(true)
        p.append("stems")
        paused = p
        MemoryPressureController.shared.trim(reason: "live-mode-enter")
    }

    func syncPausedForCoreIfLive() {
        guard isOn, core?.core != nil else { return }
        if !paused.contains("analysis") { paused.append("analysis") }
        if !paused.contains("watch") { paused.append("watch") }
    }

    private func exit() {
        if assertion != 0 { IOPMAssertionRelease(assertion); assertion = 0 }
        if let a = activity { ProcessInfo.processInfo.endActivity(a); activity = nil }
        if let c = core?.core {
            core?.liveGate.release(c, workers: core?.analysisWorkers ?? 2)
        }
        Stems.setPaused(false)
        paused = []
    }
}
