import SummitObjC
import SummitUI
import SwiftUI

/// [r33] A SwiftUI side panel of Lighting comes in over a few frames the first time it is shown, one part per frame:
/// built in one go, Rig and Pixel bars held the main thread for 35-50 ms on the click. Kept (complete) after.
@MainActor @Observable final class LightPanelStage {
    /// Parts 0...n are there.
    private(set) var n: Int
    /// Its tab is the one shown (animations rest otherwise).
    var shown = true
    @ObservationIgnored private let last: Int

    init(last: Int) {
        self.last = last
        n = RowStage.live ? 0 : last
        if n < last { step() }
    }
    private func step() {
        SummitVeilActing(0.1)   // no click in these frames: the hidden screens are not walked for them
        ShellRunLoop.after(0.012) { [weak self] in
            guard let self, self.n < self.last else { return }
            self.n += 1
            self.step()
        }
    }
}
