import Foundation
import PerformEngine

/// [crashaudit] Leaving the process without C++ static destructors.
///
/// `exit()` runs the static destructors of the C++ libraries linked into the app (ONNX Runtime's type and op-schema
/// tables) on the calling thread while other threads keep running. A Rust worker that is still building an ONNX
/// Runtime session (`summit_ml::models::session_with`: analysis, embeddings, all-in-one) then reads freed tables and
/// segfaults in `onnxruntime::DataTypeImpl::GetDataType` (crash reports Summit-2026-12-19-1643xx..1649xx: snapshot
/// runs exiting while the analysis queue loaded CLAP / all-in-one). Nothing in Summit needs those destructors: the
/// databases commit per transaction, preferences are flushed here, and stdout / stderr are flushed so piped output
/// (snapshot lines, test reports) is complete. Every scripted exit (snapshots, UI tests, CLI modes) leaves through
/// here; a real Quit leaves through the same `_exit` from `PerformBackgroundHold.installQuitGuard`'s atexit handler.
enum ProcessExit {
    nonisolated static func leave(_ code: Int32) -> Never {
        UserDefaults.standard.synchronize()
        fflush(stdout)
        fflush(stderr)
        _exit(code)
    }

    /// Runs first in `leaveOnExit`'s handler (the quit guard's wait for the analysis queue).
    nonisolated(unsafe) static var wait: (() -> Void)?

    /// Makes the coming `exit()` leave through `leave(0)` (`exit()`'s status is not passed to atexit handlers; a
    /// real Quit is always 0). Register it at quit time: atexit / __cxa_atexit entries run newest first, and the C++
    /// libraries register static destructors on first use (an ONNX session build registers some), so a handler from
    /// launch would run after them.
    nonisolated static func leaveOnExit() {
        atexit {
            ProcessExit.wait?()
            ProcessExit.leave(0)
        }
    }
}

/// [crashaudit] `Summit --exit-race-probe <scratch dir> [--delay s] [--plain]`: opens a scratch database, starts model
/// loads on background threads (`ml.warm`: the CLAP text session, outside the analysis queue), waits `--delay` seconds
/// and calls `exit(0)` while they may still be building the ONNX Runtime session, as a real Quit does: with the quit
/// guard's handler registered first (`ProcessExit.leaveOnExit`), or with `--plain` without it, as before (that
/// segfaults in onnxruntime::DataTypeImpl::GetDataType / onnx::OpSchema::~OpSchema). `ProcessExitTests` runs it.
enum ExitRaceProbe {
    static func runIfRequested() {
        let a = CommandLine.arguments
        guard let i = a.firstIndex(of: "--exit-race-probe"), i + 1 < a.count else { return }
        let dir = URL(fileURLWithPath: a[i + 1], isDirectory: true)
        let delay = a.firstIndex(of: "--delay").flatMap { $0 + 1 < a.count ? Double(a[$0 + 1]) : nil } ?? 0.1
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        guard let core = try? SummitCore(path: dir.appendingPathComponent("core.db").path) else {
            print("exit-race-probe: no database"); ProcessExit.leave(2)
        }
        for _ in 0..<3 { _ = try? core.callRaw("ml.warm") }
        usleep(useconds_t(max(0, delay) * 1_000_000))
        print("exit-race-probe: leaving")
        fflush(stdout)
        if !a.contains("--plain") { ProcessExit.leaveOnExit() }
        exit(0)
    }
}
