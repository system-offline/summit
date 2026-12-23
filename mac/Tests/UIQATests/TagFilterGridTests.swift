import AppKit
import SummitKit
import SwiftUI
import Testing
@testable import Summit
@testable import SummitUI

extension UIQA {
/// [r33] The tag filter's drawn tags: a click includes, excludes, clears; every tag is there, none over another.
@MainActor @Suite(.serialized) struct TagFilterGridTests {
    @Test func clicksGoThroughTheThreeStates() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.library), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            TagsUITests.tagged(app)
            try #require(app.tags.tags.count > 3, "the test library has no tags")
            var filter = TrackFilter()
            let g = TagFilterGridView()
            g.toggle = { id in
                if filter.include.contains(id) { filter.include.remove(id); filter.exclude.insert(id) }
                else if filter.exclude.contains(id) { filter.exclude.remove(id) } else { filter.include.insert(id) }
                g.set(app.tags, include: filter.include, exclude: filter.exclude)
            }
            g.set(app.tags, include: [], exclude: [])
            let h = g.fit(440)
            #expect(Set(g.chips.map(\.tag.id)) == Set(app.tags.categories.flatMap { app.tags.tags(in: $0.id) }.map(\.id)))
            for (i, a) in g.chips.enumerated() {
                #expect(a.frame.maxX <= 440 && a.frame.maxY <= h)
                #expect(!g.chips.dropFirst(i + 1).contains { $0.frame.intersects(a.frame) }, "\(a.tag.name) is under another tag")
            }
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 440, height: h), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false; w.alphaValue = 0
            defer { w.close() }
            w.contentView = g
            let id = g.chips[2].tag.id
            @MainActor func click() {
                let f = g.chips.first { $0.tag.id == id }!.frame, p = g.convert(CGPoint(x: f.midX, y: f.midY), to: nil)
                for t in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                    let e = NSEvent.mouseEvent(with: t, location: p, modifierFlags: [], timestamp: 0, windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
                    t == .leftMouseDown ? g.mouseDown(with: e) : g.mouseUp(with: e)
                }
            }
            click(); #expect(filter.include == [id] && filter.exclude.isEmpty)
            click(); #expect(filter.include.isEmpty && filter.exclude == [id])
            click(); #expect(filter.include.isEmpty && filter.exclude.isEmpty)
            let ax = g.accessibilityChildren() as? [NSAccessibilityElement]
            #expect(ax?.count == g.chips.count)
            // A picture to look at, with one of each state.
            if let out = ProcessInfo.processInfo.environment["SUMMIT_SHOT_DIR"] {
                let b = TrackFilter(include: [g.chips[1].tag.id], exclude: [g.chips[4].tag.id])
                let v = NSHostingView(rootView: TrackFilterPopover(filter: .constant(b)).environment(app).environment(\.colorScheme, .dark).background(Tokens.menuBg))
                v.frame = NSRect(origin: .zero, size: v.fittingSize)
                w.setContentSize(v.frame.size); w.contentView = v
                try await Task.sleep(for: .milliseconds(300))
                v.layoutSubtreeIfNeeded()
                let r = try #require(v.bitmapImageRepForCachingDisplay(in: v.bounds))
                v.cacheDisplay(in: v.bounds, to: r)
                try r.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out + "/tagfilter.png"))
            }
        }
    }
}
}
