import AppKit
import PerformEngine
import SummitCoreKit

/// [crashproof] Background analysis (BPM / grid / key / waveforms, the ML embeddings and the library-wide beat-grid
/// re-analysis) is held while any deck plays, so it never competes with the audio thread mid-mix. It resumes a while
/// after the last deck stops (cueing and previewing don't make it thrash). Whether analysis runs at all is still the
/// user's setting (Settings › Library › Analysis); Live mode stops it outright. Shown there as "held while a deck
/// plays".
@MainActor
final class PerformBackgroundHold {
    static let shared = PerformBackgroundHold()

    /// Seconds with nothing playing before analysis picks up again.
    var resumeAfter: Double = 20

    private(set) var held = false
    private var resumeTask: Task<Void, Never>?
    /// For tests: what the hold sent ("pause" / "resume").
    var onSend: ((Bool) -> Void)?

    private var core: SummitCore? { LiveMode.shared.core?.core }

    /// PerformModel calls this whenever a deck starts or stops.
    func playbackChanged(anyPlaying: Bool) {
        if anyPlaying {
            resumeTask?.cancel()
            resumeTask = nil
            if !held { send(true) }
        } else if held, resumeTask == nil {
            let wait = resumeAfter
            resumeTask = Task { [weak self] in
                try? await Task.sleep(for: .seconds(wait))
                guard !Task.isCancelled, let self else { return }
                self.resumeTask = nil
                self.send(false)
            }
        }
    }

    /// For tests: forget any hold left by an earlier test (no messages sent).
    func resetForTests() {
        resumeTask?.cancel()
        resumeTask = nil
        held = false
        LiveActivityGate.shared.setPlaybackHeld(false)
        if let a = awake { ProcessInfo.processInfo.endActivity(a); awake = nil }
        Stems.setHeld(false)
    }

    /// The display stays awake (and the Mac unlocked) while a deck plays: a set run from a controller touches neither
    /// keyboard nor mouse. Live mode does the same for as long as it is on.
    private(set) var awake: NSObjectProtocol?

    private func send(_ on: Bool) {
        held = on
        LiveActivityGate.shared.setPlaybackHeld(on)
        if on, awake == nil {
            awake = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .idleDisplaySleepDisabled], reason: "Summit: a deck is playing")
        } else if !on, let a = awake {
            ProcessInfo.processInfo.endActivity(a)
            awake = nil
        }
        onSend?(on)
        // [perflib] Background stem separation (GPU + CPU) waits too; a deck's own Prepare stems still runs.
        Stems.setHeld(on)
        guard let c = core else { return }
        let json = on ? #"{"on": true, "reason": "playing"}"# : #"{"on": false, "reason": "playing"}"#
        Task.detached(priority: .userInitiated) { _ = try? c.callRaw("analysis.pause", json) }
    }
}

// MARK: quit

/// The core, for the exit handler (set on the main thread, read at exit).
nonisolated(unsafe) private var quitGuardCore: SummitCore?

extension PerformBackgroundHold {
    /// [crashproof] Crash report Summit-2026-12-18-025845: quitting while an analysis worker was building an
    /// ONNX Runtime session. `exit()` ran the C++ static destructors (onnx::TypeProto) under it and the worker
    /// segfaulted. On quit the queue is cancelled (willTerminate, non-blocking) and an `atexit` handler is
    /// registered; exit() runs it after every willTerminate observer (session file, recording, windows) and before
    /// any static destructor registered earlier: it gives the worker up to 1.5 s to put its track back and leaves
    /// with `_exit` (ProcessExit), so no destructor runs under any model thread.
    func installQuitGuard() {
        quitGuardCore = core
        NotificationCenter.default.addObserver(forName: NSApplication.willTerminateNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated {
                quitGuardCore = PerformBackgroundHold.shared.core
                _ = try? quitGuardCore?.callRaw("analysis.pause", #"{"on": true, "reason": "quit"}"#)
                // [crashaudit] Registered now, not at launch: exit() runs atexit / __cxa_atexit entries newest first,
                // and ONNX Runtime / protobuf (and the dlopen'd stems libraries) register their static destructors
                // on first use, after launch. A handler from launch ran after them, too late.
                ProcessExit.wait = quitGuardWait
                ProcessExit.leaveOnExit()
            }
        }
    }
}

/// [crashaudit] Gives the analysis queue up to 1.5 s to put its track back after `analysis.pause`. Model threads also
/// run outside the queue (`ml.warm` / vibe search text embeddings, run-now analysis, the sections thread), so this
/// can't prove no ONNX session is being built: the exit after it skips the static destructors either way.
private func quitGuardWait() {
    guard let c = quitGuardCore else { return }
    let busy = { (try? c.status())?.analysis.current.isEmpty == false }
    let t0 = Date()
    while busy(), Date().timeIntervalSince(t0) < 1.5 { usleep(20_000) }
}
