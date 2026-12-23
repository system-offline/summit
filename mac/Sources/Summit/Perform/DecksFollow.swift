import AppKit
import SummitUI

/// [r32] The deck count as the parts around the decks see it. A 2 ⇄ 4 switch moves the decks at once; the FX strip and
/// the browser's LOAD column follow in the next frames, so no single frame does all of it.
@MainActor final class DecksFollow {
    private var shown: Int?
    private var want = 2
    private var waiting = false
    func value(_ now: Int, after s: TimeInterval, _ refresh: @escaping @MainActor () -> Void) -> Int {
        want = now
        guard let shown, RowStage.live else { self.shown = now; return now }
        if shown != now, !waiting {
            waiting = true
            RunLoop.main.add(Timer(timeInterval: s, repeats: false) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.waiting = false
                    if self.shown != self.want { self.shown = self.want; refresh() }
                }
            }, forMode: .common)
        }
        return shown
    }
}
