import AppKit
import SummitObjC

/// [uifix] `SUMMIT_LAYOUT_TRACE=1`: every 2 s, print to stderr which views asked for layout (SummitObjC's tracer). An idle screen should print nothing; `SUMMIT_LAYOUT_TRACE=stacks` also
/// prints the first call stack of each key. Diagnosis only, off by default.
@MainActor
enum LayoutTrace {
    static func startIfRequested() {
        guard let mode = ProcessInfo.processInfo.environment["SUMMIT_LAYOUT_TRACE"], !mode.isEmpty else { return }
        SummitLayoutTraceInstall()
        let t = Timer(timeInterval: 2, repeats: true) { _ in
            MainActor.assumeIsolated {
                let c = SummitLayoutTraceCounts(), s = SummitLayoutTraceStacks()
                SummitLayoutTraceReset()
                guard !c.isEmpty else { return }
                var out = "layout trace (2 s):\n"
                for (k, n) in c.sorted(by: { $0.value.intValue > $1.value.intValue }).prefix(12) {
                    out += "  \(n.intValue)\t\(k)\n"
                    if mode == "stacks", let st = s[k] { out += st.split(separator: "\n").map { "      " + $0 }.joined(separator: "\n") + "\n" }
                }
                FileHandle.standardError.write(out.data(using: .utf8)!)
            }
        }
        RunLoop.main.add(t, forMode: .common)
    }
}
