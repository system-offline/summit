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

    private func send(_ on: Bool) {
        held = on
        onSend?(on)
        guard let c = core else { return }
        let json = on ? #"{"on": true, "reason": "playing"}"# : #"{"on": false}"#
        Task.detached(priority: .userInitiated) { _ = try? c.callRaw("analysis.pause", json) }
    }
}

// MARK: quit

/// The core, for the exit handler (set on the main thread, read at exit).
nonisolated(unsafe) private var quitGuardCore: SummitCore?

extension PerformBackgroundHold {
    /// [crashproof] Crash report Summit-2026-12-18-025845: quitting while an analysis worker was building an
    /// ONNX Runtime session. `exit()` ran the C++ static destructors (onnx::TypeProto) under it and the worker
    /// segfaulted. On quit the queue is cancelled (willTerminate, non-blocking); then an `atexit` handler, which
    /// runs after every willTerminate observer (session file, recording, windows) and before the static
    /// destructors registered at load, gives the worker up to 1.5 s to put its track back, and if it is still in
    /// native code leaves with `_exit` so no destructor runs under it.
    func installQuitGuard() {
        quitGuardCore = core
        NotificationCenter.default.addObserver(forName: NSApplication.willTerminateNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated {
                quitGuardCore = PerformBackgroundHold.shared.core
                _ = try? quitGuardCore?.callRaw("analysis.pause", #"{"on": true, "reason": "quit"}"#)
            }
        }
        atexit {
            guard let c = quitGuardCore else { return }
            let busy = { (try? c.status())?.analysis.current.isEmpty == false }
            let t0 = Date()
            while busy(), Date().timeIntervalSince(t0) < 1.5 { usleep(20_000) }
            if busy() {
                FileHandle.standardError.write("quit: analysis still in native code; leaving without static destructors\n".data(using: .utf8)!)
                UserDefaults.standard.synchronize()
                _exit(0)
            }
        }
    }
}
