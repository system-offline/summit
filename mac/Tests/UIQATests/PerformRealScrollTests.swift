import AppKit
import Testing
@testable import Summit
@testable import SummitUI

/// [r37] Scrolls and pinches on a screen are that screen's. The test window can't post real trackpad events (they carry
/// no window), so releases up to 36 shipped with Tree, kept hidden, taking every one of them; these check who would.
extension UIQA {
    @MainActor @Suite(.serialized) struct GestureOwnerTests {
        @Test func hiddenTreeTakesNoScrollOrPinch() async throws {
            try await PerformSetTests.onScreen { h, app, _ in
                app.router.go(.tree); h.pump(1.2)
                let root = try #require(h.window.contentView)
                let c = try #require(PerformSetTests.find(root, StageEvents.CatcherView.self).first, "Tree's stage isn't there")
                let mid = c.convert(NSPoint(x: c.bounds.midX, y: c.bounds.midY), to: nil)
                #expect(c.takes(mid), "Tree on screen: its own scrolls")
                for s in [Screen.perform, .library, .playlists, .lighting] {
                    app.router.go(s); h.pump(0.8)
                    let kept = PerformSetTests.find(root, StageEvents.CatcherView.self)
                    print("[gesture] \(s.rawValue): \(kept.count) hidden Tree stages in the window, over the point: \(kept.filter { $0.bounds.contains($0.convert(mid, from: nil)) }.count)")
                    for v in kept {
                        #expect(!v.takes(mid), "\(s.rawValue): the hidden Tree takes its scrolls")
                    }
                }
                app.router.go(.tree); h.pump(0.5)
                #expect(PerformSetTests.find(root, StageEvents.CatcherView.self).contains { $0.takes(mid) }, "back on Tree: its scrolls again")
            }
        }

        /// Over Perform's lists and waveforms the event reaches the right view, and a list stays where it was scrolled.
        @Test(arguments: [2, 6]) func scrollReachesPerform(_ decks: Int) async throws {
            try await PerformSetTests.onScreen { h, app, m in
                app.router.go(.tree); h.pump(0.8); app.router.go(.perform); h.pump(0.8)
                try await PerformLayoutTests.load(decks)
                m.setDeckCount(decks); h.pump(1)
                defer { for d in 0..<decks where m.decks[d].playing { m.togglePlay(d) }; m.deckCount = 2 }
                for d in 0..<decks where !m.decks[d].playing { m.togglePlay(d) }
                h.pump(0.5)
                let root = try #require(h.window.contentView)
                func hit(_ v: NSView, _ fx: CGFloat, _ fy: CGFloat) -> NSView? {
                    let p = v.convert(NSPoint(x: v.bounds.minX + v.bounds.width * fx, y: v.bounds.minY + v.bounds.height * fy), to: nil)
                    return root.hitTest(root.superview?.convert(p, from: nil) ?? p)
                }
                let lists = PerformSetTests.find(root, PerformFitScrollView.self).filter { !$0.isHiddenOrVeiled }
                let sv = try #require(lists.first)
                for (x, y) in [(0.1, 0.2), (0.5, 0.5), (0.8, 0.8)] { #expect(hit(sv, x, y)?.isDescendant(of: sv) == true, "the list doesn't get the scroll") }
                let clip = sv.contentView, y = clip.bounds.minY + 150
                clip.scroll(to: NSPoint(x: clip.bounds.minX, y: y)); sv.reflectScrolledClipView(clip)
                h.pump(2)
                #expect(abs(clip.bounds.minY - y) < 1, "the list went back by itself: \(clip.bounds.minY), not \(y)")
                let zooms = PerformSetTests.find(root, PerformWaveView.self).filter { $0.kind == .zoom && !$0.isHiddenOrVeiled }
                #expect(zooms.count == decks)
                for z in zooms { #expect(hit(z, 0.5, 0.5) === z, "deck \(z.deck): the waveform doesn't get the pinch, \(hit(z, 0.5, 0.5).map { "\(type(of: $0))" } ?? "nothing") does") }
            }
        }

        /// AppKit doesn't keep a tooltip's owner alive: only `addTip` (an owner that is never freed) may register one.
        @Test func tooltipsHaveOneLivingOwner() throws {
            let src = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Sources")
            let files = try #require(FileManager.default.enumerator(at: src, includingPropertiesForKeys: nil))
            var n = 0
            for case let f as URL in files where f.pathExtension == "swift" && f.lastPathComponent != "SafeTips.swift" {
                n += 1
                let text = try String(contentsOf: f, encoding: .utf8)
                #expect(!text.contains("addToolTip("), "\(f.lastPathComponent): use addTip(rect)")
            }
            #expect(n > 100)
        }
    }
}
