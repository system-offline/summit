import AppKit
import SwiftUI
import Testing
import SummitKit
@testable import Summit

/// [crashaudit] Monkey test for lifecycle crashes: the real app view, every sidebar screen in order and in random order
/// (Map <-> others above all), resized between the full-screen sizes, its hosting view taken out of the window and put
/// back, moved to a second window and back, 2 <-> 4 decks, lighting Off / Low / High, the track-info sheet opened and
/// closed. Release 20 crashed on the second visit to Map (the canvas re-entered a window, `attach(layer:)` changed a
/// CAMetalLayer that already had a display link, NSException). A crash here kills the test process: the gate fails.
///
/// Scratch everything (UIQAEnv: null audio output, scratch lighting / session folders, no DMX output configured), a
/// fake library with a map layout, a fixed random seed (reproducible), about a minute.
extension UIQA {
@MainActor @Suite(.serialized) struct ScreenStressTests {
    /// Every screen, Map first and between the others.
    static let screens: [Screen] = Screen.allCases

    @Test func cycleScreensResizeAndReparent() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            MapCanvasView.liveLayerInSnapshot = true   // the real CAMetalLayer + CAMetalDisplayLink path
            defer { MapCanvasView.liveLayerInSnapshot = false; PerformModel.shared.deckCount = 2 }
            var rng = SeededRandom(seed: 0x5EED_C0DE)
            let app = AppModel(route: Route(.library), snapshot: true)
            app.library.apply(try UIQALibrary.payload(withMap: true))
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            let second = NSWindow(contentRect: NSRect(x: -30000, y: -30000, width: 1352, height: 841), styleMask: [.borderless],
                                  backing: .buffered, defer: false)
            second.isReleasedWhenClosed = false
            second.alphaValue = 0
            second.ignoresMouseEvents = true
            second.orderFrontRegardless()
            defer { second.contentView = nil; second.close() }
            var steps = 0
            let t0 = Date()

            @MainActor func visit(_ s: Screen, _ pump: Double = 0.04) {
                app.router.go(s)
                h.pump(pump)
                steps += 1
                if s == .map, let c = MapModel.shared(for: app).canvas {
                    #expect(c.window != nil, "step \(steps): the map canvas isn't in a window after switching to Map")
                }
            }
            // 1. In order, three times (Map <-> each neighbour), then Map <-> every other screen.
            for _ in 0..<3 { for s in Self.screens { visit(s) } }
            for s in Self.screens where s != .map { visit(.map); visit(s) }
            // 2. Random order with resizes, re-parenting, decks, lighting and the sheet mixed in.
            for i in 0..<160 {
                visit(Self.screens[rng.next(Self.screens.count)], 0.02)
                switch rng.next(10) {
                case 0: h.resize(UIHost.fullScreenSizes[rng.next(UIHost.fullScreenSizes.count)])
                case 1:   // out of the window and back (switching Spaces / full screen re-parents views)
                    h.window.contentView = nil; h.pump(0.02)
                    h.window.contentView = h.host; h.pump(0.03)
                case 2:   // to a second window and back (a detached screen window, another display)
                    h.window.contentView = nil
                    second.contentView = h.host; h.pump(0.03)
                    second.contentView = nil
                    h.window.contentView = h.host; h.pump(0.03)
                case 3: PerformModel.shared.deckCount = PerformModel.shared.deckCount == 2 ? 4 : 2
                case 4: LightEnergy.shared.set([.off, .low, .high][rng.next(3)])
                case 5: app.trackInfoIndex = 0; h.pump(0.05); app.trackInfoIndex = nil
                case 6: visit(.map); visit(Self.screens[rng.next(Self.screens.count)])
                case 7: app.router.back(); h.pump(0.02)
                default: break
                }
                if i % 40 == 39 { await Task.yield() }
            }
            LightEnergy.shared.set(.off)
            h.resize(UIHost.fullScreen1512)
            visit(.map, 0.1)
            #expect(h.actualSize == UIHost.fullScreen1512)
            print(String(format: "screen stress: %d screen switches in %.1fs", steps, Date().timeIntervalSince(t0)))
        }
    }
}
}

/// Deterministic generator (SplitMix64) so a failing sequence replays the same way.
struct SeededRandom {
    private var state: UInt64
    init(seed: UInt64) { state = seed }
    mutating func next(_ n: Int) -> Int {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        z ^= z >> 31
        return Int(z % UInt64(max(n, 1)))
    }
}

extension UIQALibrary {
    /// The fake library plus a 2D map layout (a spiral), so the Map screen shows its canvas.
    static func payload(count: Int = 40, withMap: Bool) throws -> LibraryPayload {
        var p = try payload(count: count)
        guard withMap else { return p }
        let n = (0..<count).map(Double.init)
        let layout: [String: [Double]] = ["x": n.map { cos($0 * 0.5) * $0 }, "y": n.map { sin($0 * 0.5) * $0 },
                                          "c": n.map { $0.truncatingRemainder(dividingBy: 4) }, "f": n.map { $0.truncatingRemainder(dividingBy: 2) }]
        let json = try JSONSerialization.data(withJSONObject: ["spaces": ["combined": layout],
                                                               "spaceList": [["key": "combined", "label": "Combined"]]])
        struct Extra: Decodable { var spaces: [String: Space]; var spaceList: [SpaceInfo] }
        let e = try JSONDecoder().decode(Extra.self, from: json)
        p.spaces = e.spaces
        p.spaceList = e.spaceList
        p.defaultSpace = "combined"
        return p
    }
}
