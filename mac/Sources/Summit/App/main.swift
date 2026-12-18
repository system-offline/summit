import AppKit
import SummitKit
import SummitUI

// Entry point. `Summit --snapshot <screen> [--size 1440x900] [--out file.png] [--wait 1.0] [--param x]`
// renders one screen offscreen to a PNG and exits (see scripts/snap.sh).
let app = NSApplication.shared
MainActor.assumeIsolated { VizDemo.runIfRequested(app) }   // --viz-demo / --viz-bench / --viz-live (Lighting visualizer)
let delegate = MainActor.assumeIsolated { AppDelegate() }
app.delegate = delegate
app.run()
