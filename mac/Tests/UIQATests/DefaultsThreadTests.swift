import AppKit
import Foundation
import Testing
@testable import Summit

/// [int] A defaults write from a background thread must not trap any main-actor `didChangeNotification` observer
/// (TreeModel saved from a detached task: "Trace/BPT trap: 5" at launch with Lighting built). Every screen with such an
/// observer is built (Perform, Lighting hidden-built ahead, Playlists, Library), then `UserDefaults.standard`, the
/// FastPrefs suite and the Tree suite are written from background threads; a trap kills the test process.
extension UIQA {
@MainActor @Suite(.serialized) struct DefaultsThreadTests {
    @Test func backgroundDefaultsWritesDontTrap() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.3)
            for s in [Screen.lighting, .playlists, .library, .perform] { app.router.go(s); h.pump(0.4) }
            let stores: [UserDefaults] = [.standard, FastPrefs.store, TreeModel.store]
            nonisolated(unsafe) let all = stores
            let done = DispatchGroup()
            for i in 0..<12 {
                done.enter()
                DispatchQueue.global(qos: .utility).async {
                    let d = all[i % all.count]
                    d.set(i, forKey: "uiqa.bgwrite")
                    d.removeObject(forKey: "uiqa.bgwrite")
                    done.leave()
                }
            }
            while done.wait(timeout: .now()) == .timedOut { h.pump(0.02) }
            h.pump(0.3)   // the hops land on the main queue
            #expect(h.window.contentView != nil)
        }
    }
}
}
