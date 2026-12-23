import SwiftUI

/// [r33] The first time a SwiftUI view is shown, the Swift runtime puts its type together from its name; for a panel of
/// nested stacks that is 5-20 ms on the click that opens it. Asking for the type is safe on any thread and lasts until
/// quit, so it happens once in the background after launch.
enum WarmTypes {
    nonisolated(unsafe) private static var sink = 0
    @inline(never) @_optimize(none) nonisolated private static func touch<V: View>(_ v: V.Type) { sink &+= ObjectIdentifier(V.Body.self).hashValue }

    @MainActor private static var ran = false
    @MainActor static func run() {
        guard !ran else { return }
        ran = true
        LightRigModel.shared.loadSoon()
        LightPixelModel.shared.loadSoon()
        Task.detached(priority: .utility) {
            touch(LightRigPanel.self); touch(LightRigPlan.self)
            touch(LightPixelPanel.self); touch(LightPixelPreviewView.self)
            touch(LightShowsPanel.self); touch(LB2PerceptionTest.self); touch(LightSyncBatchBar.self)
            touch(SVPVideosView.self); touch(SVPMakeButton.self)
            touch(TrackFilterPopover.self); touch(ToolsPopover.self); touch(RecordingsPopover.self); touch(LiveHealthPopover.self)
            touch(StemsActivityPopover.self); touch(FidelityDeckPopover.self); touch(FidelityMasterPopover.self); touch(PerformStemsInfo.self); touch(PerformShiftOptions.self)
        }
    }
}
