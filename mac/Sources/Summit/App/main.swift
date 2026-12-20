import AppKit
import SummitCoreKit
import SummitKit
import SummitUI

// Entry point. `Summit --snapshot <screen> [--size 1440x900] [--out file.png] [--wait 1.0] [--param x]`
// renders one screen offscreen to a PNG and exits (see scripts/snap.sh).
// `Summit --core-import`: create Summit's own database from a copy of the old one (what the first launch does),
// print the import report and exit. Refuses when the database already exists.
if CommandLine.arguments.contains("--core-import") { CoreImportCommand.run() }
ExitRaceProbe.runIfRequested()   // [crashaudit] --exit-race-probe: ProcessExitTests
SVRCLI.runIfRequested()   // --video-render / --video-info / --video-check (show-video renderer harness)
CLGCheck.runIfRequested()   // [changelog] --changelog-check: bundle.sh verifies the bundled CHANGELOG.md
SVPCLI.runIfRequested()   // [video] --video-make / --video-probe (show-video pipeline harness)
let app = NSApplication.shared
MainActor.assumeIsolated { VizDemo.runIfRequested(app) }   // --viz-demo / --viz-bench / --viz-live (Lighting visualizer)
MainActor.assumeIsolated { VizPixelSnap.runIfRequested(app) }   // [pixels] --viz-pixels <outdir>: pixel-bar pattern stills
let delegate = MainActor.assumeIsolated { AppDelegate() }
app.delegate = delegate
app.run()

enum CoreImportCommand {
    static func run() -> Never {
        guard let paths = CorePaths.resolve(testMode: false) else {
            print("no database for this launch (snapshot / test mode without SUMMIT_CORE_DB)"); ProcessExit.leave(2)
        }
        if FileManager.default.fileExists(atPath: paths.db.path) { print("already exists: \(paths.db.path)"); ProcessExit.leave(1) }
        do {
            let r = try CoreSetup.importLegacy(paths)
            print("imported \(paths.legacy.path) (a copy) → \(paths.db.path)")
            print(String(decoding: r, as: UTF8.self))
            ProcessExit.leave(0)
        } catch {
            print("import failed: \(error)"); ProcessExit.leave(1)
        }
    }
}
