import AppKit
import PerformEngine
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// The effects strip as it is played: real events through the window, the engine's own state read back, decks playing.
/// `FXSTRIP_SHOTS=<dir>`: pictures at every size and deck count.
extension UIQA {
@MainActor @Suite(.serialized) struct FXStripTests {
    static let sizes = [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945), CGSize(width: 1440, height: 869)]

    @Test func shots() async throws {
        guard let dir = ProcessInfo.processInfo.environment["FXSTRIP_SHOTS"] else { return }
        try FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            SummitFonts.register()
            let m = PerformModel.shared
            defer { m.deckCount = 2 }
            for decks in [2, 4, 6] {
                try await PerformLayoutTests.load(decks)
                m.deckCount = decks
                PerformLowerTests.fxSetup()
                for size in Self.sizes {
                    let app = AppModel(route: Route(.perform), snapshot: true)
                    app.library.apply(try UIQALibrary.payload(count: 200))
                    let h = UIHost(size: size) { RootView().environment(app) }
                    h.pump(1.2)
                    for open in [true, false] {
                        PKPrefs.shared.fxOpen = open
                        h.pump(0.6)
                        h.savePNG("\(dir)/fx-\(decks)-\(Int(size.width))x\(Int(size.height))-\(open ? "open" : "closed").png")
                    }
                    PKPrefs.shared.fxOpen = true
                    h.close()
                }
            }
        }
        }
    }
}
}
