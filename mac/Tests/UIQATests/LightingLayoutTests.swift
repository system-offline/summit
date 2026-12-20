import AppKit
import SwiftUI
import Testing
@testable import Summit

/// [uifix] Lighting screen layout: dragging the right panel's divider (Tracks / Light shows / Pixel bars) resizes the
/// stage column and the panel only. The deck strip above (deck A–D headers, crossfader) never moves, nothing overlaps,
/// nothing leaves the window. Run at every full-screen size Summit is used at.
extension UIQA {
@MainActor @Suite(.serialized) struct LightingLayoutTests {
    @Test(arguments: UIHost.fullScreenSizes, [2, 4])
    func sidebarDragNeverMovesTheDecks(_ size: CGSize, _ decks: Int) async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let defaults = UserDefaults.standard
        let saved = defaults.object(forKey: "light.panelWidth")
        defer { if let saved { defaults.set(saved, forKey: "light.panelWidth") } else { defaults.removeObject(forKey: "light.panelWidth") } }
        PerformModel.shared.deckCount = decks
        defaults.set(420.0, forKey: "light.panelWidth")
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: size) { RootView().environment(app) }
        defer { h.close(); PerformModel.shared.deckCount = 2 }
        h.pump(0.8)
        #expect(h.actualSize == size, "the harness must honour the requested size exactly")
        let ids = (0..<decks).map { "light.deck.\($0)" } + ["light.xf", "light.deckRow"]
        let base = Dictionary(uniqueKeysWithValues: ids.compactMap { id in h.frame(id).map { (id, $0) } })
        #expect(base.count == ids.count, "deck strip anchors missing: \(Set(ids).subtracting(base.keys))")
        let bounds = CGRect(origin: .zero, size: size)
        // The panel from its minimum to its maximum (60 % of the screen), and a few values beyond both ends.
        let maxW = Double(size.width) * 0.6
        for w in stride(from: 200.0, through: maxW + 200, by: 60) {
            defaults.set(w, forKey: "light.panelWidth")
            h.pump(0.12)
            await Task.yield()   // let other suites' main-actor work run between steps (pump blocks the main queue)
            for id in ids {
                guard let f = h.frame(id), let b = base[id] else { continue }
                #expect(abs(f.minX - b.minX) < 0.5 && abs(f.width - b.width) < 0.5 && abs(f.minY - b.minY) < 0.5,
                        "\(id) moved when the panel became \(Int(w)) pt wide at \(Int(size.width))×\(Int(size.height)): \(b) → \(f)")
            }
            let row = Dictionary(uniqueKeysWithValues: ids.dropLast().compactMap { id in h.frame(id).map { (id, $0) } })
            #expect(UIGeometry.overlaps(row).isEmpty, "deck strip overlaps at panel \(Int(w)): \(UIGeometry.overlaps(row))")
            let cols = ["light.stageColumn", "light.panel", "light.deckRow"]
            let colFrames = Dictionary(uniqueKeysWithValues: cols.compactMap { id in h.frame(id).map { (id, $0) } })
            #expect(UIGeometry.outside(colFrames, bounds: bounds).isEmpty,
                    "off screen at panel \(Int(w)), \(Int(size.width))×\(Int(size.height)): \(UIGeometry.outside(colFrames, bounds: bounds)) \(colFrames)")
            if let s = colFrames["light.stageColumn"], let p = colFrames["light.panel"] {
                #expect(s.maxX <= p.minX + 1, "stage column runs under the panel at \(Int(w)): \(s) / \(p)")
                #expect(s.width >= 300, "stage squashed to \(s.width) pt at panel \(Int(w))")
            }
        }
            }
    }
}
}
