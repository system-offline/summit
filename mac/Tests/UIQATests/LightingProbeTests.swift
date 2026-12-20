import AppKit
import PerformEngine
import SwiftUI
import Testing
@testable import Summit

extension UIQA {
@MainActor @Suite(.serialized) struct LightingProbeTests {
    @Test func probeLightingParts() async throws {
        guard ProcessInfo.processInfo.environment["LIGHT_PROBE"] != nil else { return }
        try await SharedStateGate.run {
        let f = try UIQA.IdleBudgetTests.fixture()
        let a = f.app
        @MainActor func env<V: View>(_ v: V) -> AnyView {
            AnyView(v.environment(a).environment(a.library).environment(a.playlists).environment(a.player)
                .environment(a.toasts).environment(a.router).environment(\.artCache, a.art).frame(width: 1512, height: 945))
        }
        let parts: [(String, @MainActor () -> AnyView)] = [
            ("screen", { env(LightScreen()) }),
            ("controlBar", { env(LightControlBar(narrow: false)) }),
            ("deckRow", { env(LightDeckRow(compact: false)) }),
            ("timeline", { env(LightTimeline(compact: false)) }),
            ("status", { env(LightStatusLine(narrow: false)) }),
            ("browser", { env(LightBrowser()) }),
            ("shows", { env(LightShowsPanel(narrow: false)) }),
            ("stage", { env(VizStageScreen(source: nil)) }),
            ("perform", { env(PerformScreen()) }),
        ]
        for (name, make) in parts {
            var ms: [Double] = []
            for _ in 0..<4 {
                f.host.host.rootView = AnyView(Color.clear)
                f.host.pump(0.2)
                let t0 = CACurrentMediaTime()
                f.host.host.rootView = make()
                f.host.pump(0.0)
                ms.append((CACurrentMediaTime() - t0) * 1000)
            }
            print("[probe] \(name): \(ms.map { Int($0) }) ms")
        }
        f.host.host.rootView = AnyView(RootView().environment(a))
        f.host.pump(0.5)
        for (from, to) in [(Screen.settings, Screen.lighting), (.lighting, .settings), (.perform, .settings), (.settings, .perform), (.perform, .lighting), (.lighting, .perform)] {
            var ms: [Double] = []
            let reps = from == .perform && to == .settings ? (Int(ProcessInfo.processInfo.environment["LIGHT_PROBE_N"] ?? "") ?? 4) : 4
            for _ in 0..<reps {
                a.router.go(from); f.host.pump(0.3)
                let t0 = CACurrentMediaTime()
                a.router.go(to); f.host.pump(0.0)
                ms.append((CACurrentMediaTime() - t0) * 1000)
            }
            print("[probe] \(from.rawValue) -> \(to.rawValue): \(ms.prefix(8).map { Int($0) }) ms")
        }
        a.router.go(.perform); f.host.pump(0.3)
        }
    }
}
}
