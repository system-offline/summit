import AppKit
import SwiftUI
import Testing
@testable import Summit

/// [uifix] Every main screen at every full-screen size Summit is used at (UIHost.fullScreenSizes): the window really
/// is that size, and every tagged element (`.uiAnchor`) lies inside the window. Perform's deck controls must not
/// overlap each other.
extension UIQA {
@MainActor @Suite(.serialized) struct FullScreenLayoutTests {
    @Test(arguments: [Screen.perform, .lighting, .library, .settings])
    func screenFitsEveryFullScreenSize(_ screen: Screen) async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        for size in UIHost.fullScreenSizes {
            for decks in screen == .perform || screen == .lighting ? [2, 4, 6] : [2] {
                PerformModel.shared.deckCount = decks
                let app = AppModel(route: Route(screen), snapshot: true)
                app.library.apply(try UIQALibrary.payload())
                let h = UIHost(size: size) { RootView().environment(app) }
                await Task.yield()   // let other suites' main-actor work run between sizes (pump blocks the main queue)
                h.pump(0.6)
                let tag = "\(screen.rawValue) \(Int(size.width))×\(Int(size.height)) \(decks) decks"
                #expect(h.actualSize == size, "\(tag): window is \(h.actualSize)")
                let all = UIAnchors.frames.filter { $0.value.width > 0 && $0.value.height > 0 }
                // (Settings is one long page that scrolls: below the fold is not off screen.)
                let out = UIGeometry.outside(all, bounds: CGRect(origin: .zero, size: size)).filter { screen != .settings || all[$0]!.minX < 0 || all[$0]!.maxX > size.width }
                #expect(out.isEmpty, "\(tag): off screen: \(out.map { "\($0) \(all[$0]!)" })")
                if screen == .perform {
                    for d in 0..<decks {
                        let keys = all.filter { $0.key.hasPrefix("perf.") && $0.key.hasSuffix(".\(d)") && !$0.key.hasPrefix("perf.deck.") }
                        let o = UIGeometry.overlaps(keys)
                        #expect(o.isEmpty, "\(tag): deck \(d) controls overlap: \(o)")
                    }
                }
                h.close()
            }
        }
        PerformModel.shared.deckCount = 2
            }
    }
}
}
