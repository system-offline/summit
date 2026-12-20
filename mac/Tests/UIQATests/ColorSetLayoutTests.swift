import AppKit
import PerformEngine
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [colorsets] The colour set control on the Lighting toolbar (next to Energy), its theme chips and the editor, at
/// every full-screen size: one toolbar row whatever the set (none, three themes, six themes with long names), nothing
/// overlapping or leaving the window, the output menu never pushed off; the editor inside the window.
extension UIQA {
@MainActor @Suite(.serialized) struct ColorSetLayoutTests {
    static func sets() -> [Lighting.ColorSet] {
        let t = { (id: String, name: String, c: [[Int]]) in Lighting.ColorTheme(id: id, name: name, colors: c) }
        let three = Lighting.ColorSet(id: "sat", name: "Saturday club", themes: [
            t("green", "Green", [[0, 255, 60], [150, 255, 0], [0, 190, 255], [255, 255, 255]]),
            t("blue", "Blue", [[0, 30, 255], [0, 190, 255], [130, 0, 255], [255, 255, 255], [180, 150, 255]]),
            t("red", "Red", [[255, 0, 0], [255, 60, 0], [255, 190, 0], [170, 0, 10]]),
        ])
        let six = Lighting.ColorSet(id: "long", name: "A colour set with a very long name for the festival", themes: (0..<6).map {
            t("t\($0)", "Theme number \($0 + 1) with a long name", [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255], [255, 190, 0], [130, 0, 255]])
        })
        return [three, six]
    }

    @Test(arguments: UIHost.fullScreenSizes)
    func toolbarKeepsOneRowWithAnyColourSet(_ size: CGSize) async throws {
        try await SharedStateGate.run {
        UIQAEnv.setUp()
        let cs = LColorSets.shared
        defer { cs.inject([], set: "", theme: ""); cs.editorOpen = false }
        let app = AppModel(route: Route(.lighting), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let h = UIHost(size: size) { RootView().environment(app) }
        defer { h.close() }
        let at = "\(Int(size.width))×\(Int(size.height))"
        let bounds = CGRect(origin: .zero, size: size)
        var height: CGFloat?
        for (set, theme) in [("", ""), ("sat", "green"), ("sat", "red"), ("long", "t5"), ("", "")] {
            cs.inject(Self.sets(), set: set, theme: theme)
            h.pump(0.4)
            await Task.yield()
            let tag = "\(at) set \(set.isEmpty ? "none" : set)"
            guard let tb = h.frame("light.toolbar") else { Issue.record("\(tag): toolbar missing"); continue }
            if let ht = height { #expect(abs(tb.height - ht) < 0.5, "\(tag): toolbar height \(ht) → \(tb.height)") } else { height = tb.height }
            let top = h.frames(prefix: "light.top.")
            for id in ["light.top.energy", "light.top.colorset", "light.top.output"] {
                #expect(top[id] != nil, "\(tag): \(id) missing (\(top.keys.sorted()))")
            }
            if !set.isEmpty { #expect(top["light.top.themes"] != nil, "\(tag): theme chips missing") }
            #expect(UIGeometry.outside(top, bounds: tb).isEmpty, "\(tag): outside the toolbar: \(UIGeometry.outside(top, bounds: tb)) \(top) in \(tb)")
            #expect(UIGeometry.outside(top, bounds: bounds).isEmpty, "\(tag): off screen: \(top) in \(bounds)")
            #expect(UIGeometry.overlaps(top).isEmpty, "\(tag): overlap: \(UIGeometry.overlaps(top))")
            if let o = top["light.top.output"] { #expect(o.maxX <= tb.maxX + 0.5 && o.width > 20, "\(tag): output menu squashed \(o)") }
            if let e = top["light.top.energy"] { #expect(e.width > 120, "\(tag): energy control squashed \(e)") }
        }
        // the editor: in place over the screen, inside the window
        cs.inject(Self.sets(), set: "sat", theme: "green")
        cs.editorOpen = true
        h.pump(0.4)
        if let ed = h.frame("light.colorsets.editor") {
            #expect(UIGeometry.outside(["editor": ed], bounds: bounds).isEmpty, "\(at): editor \(ed) off screen")
        } else { Issue.record("\(at): editor missing") }
            }
    }
}
}
