import Foundation
import PerformEngine

/// [swperf] Folder watching and background analysis while Live mode is on. `hold` remembers what was really running and
/// stops it; `release` starts exactly that again. A launch that finds Live mode already on (it comes back after a
/// crash) leaves its own start here instead of running it, so nothing starts mid-set and nothing is forgotten after.
/// Calls run one at a time, in order (a quick on/off can't end up watching in Live mode, or not at all).
public final class CoreLiveGate: @unchecked Sendable {
    private let queue = DispatchQueue(label: "summit.live-gate", qos: .utility)
    private var held = false
    private var watch = false
    private var analyse = false

    public init() {}

    /// Live mode on. Optional defaults supply the intended post-Live state when holding during cold-start recovery
    /// before watching or analysis had a chance to start.
    public func hold(_ core: SummitCore, defaultWatch: Bool? = nil, defaultAnalyse: Bool? = nil) {
        queue.async { [self] in
            guard !held else { return }
            held = true
            let st = try? core.status()
            watch = defaultWatch ?? (st?.watching ?? true)
            analyse = defaultAnalyse ?? (st?.analysis.running ?? false)
            try? core.stopAnalysis()
            try? core.stopWatching()
            _ = try? core.callRaw("analysis.pause", #"{"on": true, "reason": "live"}"#)
        }
    }

    /// Live mode off.
    public func release(_ core: SummitCore, workers: Int) {
        queue.async { [self] in
            guard held else { return }
            held = false
            _ = try? core.callRaw("analysis.pause", #"{"on": false, "reason": "live"}"#)
            if watch { try? core.startWatching() }
            if analyse { try? core.startAnalysis(workers: workers) }
        }
    }

    public func startWatching(_ core: SummitCore) {
        queue.sync { if held { watch = true } else { try? core.startWatching() } }
    }
    public func startAnalysis(_ core: SummitCore, workers: Int) {
        queue.sync { if held { analyse = true } else { try? core.startAnalysis(workers: workers) } }
    }
    /// The user started or stopped analysis by hand during Live mode: that is what stays afterwards.
    public func choseAnalysis(_ on: Bool) { queue.sync { if held { analyse = on } } }

    /// Waits for everything asked so far (tests).
    public func settle() { queue.sync {} }
}
