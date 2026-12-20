import Foundation
import Testing

/// [crashaudit] Leaving the process while a model thread builds an ONNX Runtime session. `exit()` ran the C++ static
/// destructors under the worker, which segfaulted in onnxruntime::DataTypeImpl::GetDataType (10 crash reports from
/// snapshot runs on 2026-12-19; the same race on a real Quit). Runs the app binary's `--exit-race-probe` (a scratch
/// database, `ml.warm` threads loading the CLAP text model, then the exit path) at several delays across the session
/// build: every run must end with status 0, never a signal. With `--plain` (the old `exit()`) the probe crashes.
/// Needs the models in ~/summit/models (read only); without them nothing loads and the test passes trivially.
@Suite struct ProcessExitTests {
    /// The app binary SwiftPM builds next to the test bundle (`<scratch>/debug/Summit`).
    static var app: URL? {
        let bundle = Bundle(for: ProcessExitMarker.self).bundleURL   // …/debug/SummitPackageTests.xctest
        let url = bundle.deletingLastPathComponent().appendingPathComponent("Summit")
        return FileManager.default.isExecutableFile(atPath: url.path) ? url : nil
    }

    static func probe(delay: Double, plain: Bool = false) throws -> (Process.TerminationReason, Int32) {
        let scratch = FileManager.default.temporaryDirectory.appendingPathComponent("summit-exitprobe-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: scratch) }
        let p = Process()
        p.executableURL = try #require(app)
        p.arguments = ["--exit-race-probe", scratch.path, "--delay", String(delay)] + (plain ? ["--plain"] : [])
        p.standardOutput = FileHandle.nullDevice
        p.standardError = FileHandle.nullDevice
        try p.run()
        p.waitUntilExit()
        return (p.terminationReason, p.terminationStatus)
    }

    @Test(.enabled(if: app != nil, "the Summit binary isn't built next to the tests"))
    func leavingWhileAModelLoadsNeverCrashes() throws {
        // The CLAP text session builds about 0.15-0.2 s after the probe starts it (on an M-series MBP): the old exit()
        // crashed in 5 of these 21 runs (0.16-0.20 s).
        for delay in stride(from: 0.10, through: 0.30, by: 0.01) {
            let (reason, status) = try Self.probe(delay: delay)
            #expect(reason == .exit && status == 0, "delay \(delay)s: \(reason == .uncaughtSignal ? "signal" : "exit") \(status)")
        }
    }
}

private final class ProcessExitMarker {}
