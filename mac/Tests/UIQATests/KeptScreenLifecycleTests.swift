import AppKit
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [aksearch] Kept SwiftUI screens get shown / hidden through one constant state object (`\.keptScreen`), not an
/// environment flip. Every lifecycle helper must still fire on each show and each hide of every kept SwiftUI screen:
/// `ScreenActiveHook`, `WhenScreenActive`, `onScreenShown` / `onScreenHidden` (a probe at each screen's root plus the
/// screen's own hooks), Map's Metal pause, Discover's spinner. Run also with `SUMMIT_KEPT_ENV_FLIP=1` (the rollback).
extension UIQA {
@MainActor @Suite(.serialized) struct KeptScreenLifecycleTests {
    static let screens: [Screen] = [.map, .tree, .sync, .settings, .discover]   // [int] Downloads removed (nodl)

    @Test func everyKeptScreenHooksFireOnShowAndHide() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            KeepAlive.screens = KeepAlive.defaultScreens
            KeepAliveProbe.on = true; KeepAliveProbe.counts = [:]
            defer { KeepAliveProbe.on = false; KeepAliveProbe.counts = [:] }
            let app = AppModel(route: Route(.library), snapshot: true)
            await app.library.applyBuildingOffMain(try ZLRun.payload())   // the library screens need a loaded library
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1.5)
            let away = Screen.search   // an AppKit screen
            let named = !KeptRootFlip.on   // the rollback has no per-screen object: no names in the probe
            for s in Self.screens {
                let n = s.rawValue
                // Two visits, two leaves.
                for _ in 0..<2 {
                    app.router.go(s); h.pump(0.5)
                    if s == .map {
                        let e = MapModel.shared(for: app).engine
                        #expect(e?.isSuspended == false, "map: Metal loop running while shown")
                    }
                    if s == .discover {
                        // The busy spinner exists only while shown (WhenScreenActive).
                        BrowseModel.shared.discoverBusy = true; h.pump(0.3)
                    }
                    app.router.go(away); h.pump(0.6)
                    if s == .map {
                        #expect(MapModel.shared(for: app).engine?.isSuspended == true, "map: Metal loop paused while away")
                    }
                    if s == .discover { BrowseModel.shared.discoverBusy = false; h.pump(0.1) }
                }
                guard named else { continue }
                let c = { (w: String) in KeepAliveProbe.count(n, w) }
                print("lifecycle \(n): " + ["root.shown", "root.hidden", "root.on", "root.off", "when.on", "when.off", "shown", "hidden"]
                    .map { "\($0) \(c($0))" }.joined(separator: ", "))
                #expect(c("root.shown") >= 2, "\(n): onScreenShown fired \(c("root.shown"))× for 2 shows")
                #expect(c("root.hidden") >= 2, "\(n): onScreenHidden fired \(c("root.hidden"))× for 2 hides")
                #expect(c("root.on") >= 1, "\(n): ScreenActiveHook saw no show (\(c("root.on")))")   // the first show may be its appear
                #expect(c("root.off") >= 2, "\(n): ScreenActiveHook saw \(c("root.off")) hides for 2")
                #expect(c("when.on") >= 2, "\(n): WhenScreenActive content appeared \(c("when.on"))× for 2 shows")
                #expect(c("when.off") >= 2, "\(n): WhenScreenActive content left \(c("when.off"))× for 2 hides")
                if s == .discover { #expect(c("when.on") >= 4, "discover: the busy spinner did not appear on each show (\(c("when.on")))") }
            }
        }
    }
}
}

/// Whether the rollback (`SUMMIT_KEPT_ENV_FLIP=1`) is on in this run.
enum KeptRootFlip { static var on: Bool { ProcessInfo.processInfo.environment["SUMMIT_KEPT_ENV_FLIP"] == "1" } }
