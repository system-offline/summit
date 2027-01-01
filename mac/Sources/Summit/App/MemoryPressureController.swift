import AppKit
import Foundation
import SummitCoreKit
import SummitKit
import SummitUI

/// Coordinates memory-pressure callbacks and Live Mode cache trimming so a 4-deck + lighting set stays bounded
/// inside the Mac's physical RAM without swapping (ADR-0014, G5).
@MainActor
final class MemoryPressureController {
    static let shared = MemoryPressureController()

    private var source: DispatchSourceMemoryPressure?
    private weak var app: AppModel?
    private var trimHandlers: [() -> Void] = []
    private(set) var trimCount = 0

    init() {}

    func attach(app: AppModel) {
        self.app = app
        guard source == nil else { return }
        let src = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .main)
        src.setEventHandler { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                let ev = src.data
                let reason = ev.contains(.critical) ? "memory-pressure-critical" : "memory-pressure-warning"
                self.trim(reason: reason)
            }
        }
        src.resume()
        source = src
    }

    func registerTrimHandler(_ handler: @escaping () -> Void) {
        trimHandlers.append(handler)
    }

    func trim(reason: String) {
        trimCount += 1
        app?.art.purgeMemory()
        RowTextCache.shared.removeAll()
        TrackCellPool.drain()
        PLTreeCellPool.drain()
        for h in trimHandlers { h() }
        if let core = app?.core.core {
            Task.detached(priority: .utility) {
                _ = try? core.callRaw("db.trim_memory")
            }
        }
        RuntimeWatchdog.shared.logEvent("memory trim reason=\(reason) count=\(trimCount)")
    }

    func stop() {
        source?.cancel()
        source = nil
    }
}
