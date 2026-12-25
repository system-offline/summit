import AppKit
import PerformEngine
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// [mixfocus] Folding the controls a controller has, and Mix focus:
/// - which parts fold for which controller, and when (the setting × a controller being there);
/// - the folded deck's line says what is on, and offers only the keys the controller lacks;
/// - at 1512x982 beside the sidebar the lanes grow by at least 60 pt with two decks, no control is left showing,
///   and unfolding puts every frame back exactly;
/// - Mix focus hides the sidebar, keeps the list at five rows, and leaving it restores the sidebar and the layout.
extension UIQA {
@MainActor @Suite(.serialized) struct MixFocusTests {
    @Test func whichControlsFoldForWhichController() {
        typealias F = PerformFocus
        #expect(F.untouched == .show, "a bare test process shows everything unless a test asks")
        #expect(!F.hidden(.auto, connected: false))
        #expect(F.hidden(.auto, connected: true))
        #expect(!F.hidden(.show, connected: true))
        #expect(F.hidden(.hide, connected: false))
        let common: Set<F.Part> = [.mixer, .tempo, .transport, .pads, .loops]
        #expect(F.covered(by: .flx10) == common.union([.beatFX, .slip, .quantize, .keylock]))
        #expect(F.covered(by: .xdjaz) == common.union([.slip, .quantize, .keylock]), "the XDJ-AZ's effects are its own: no strip to fold")
        #expect(F.covered(by: .flx4) == common.union([.beatFX]), "the FLX4 has no key lock, slip or quantize key")
        #expect(F.covered(by: nil) == common.union([.beatFX]))
    }

    @Test func stateLineSaysWhatIsOn() {
        var deck = PerformDeckUI()
        deck.synced = true; deck.keylock = true; deck.loopBeats = 4
        let flx4 = PKDeckStateLine.items(deck: deck, masterShown: false, eq: (0.0, 0.5, 0.5), filter: 0.3, filterOn: true, covered: PerformFocus.covered(by: .flx4))
        #expect(flx4.filter(\.on).map(\.text) == ["SYNC", "KEY LOCK", "LOOP 4", "LOW CUT", "FILTER LOW-PASS"])
        #expect(Set(flx4.filter(\.click).compactMap(\.part)) == [.keylock, .slip, .quantize], "what the FLX4 lacks stays clickable")
        let flx10 = PKDeckStateLine.items(deck: deck, masterShown: true, eq: (0.5, 0.5, 0.5), filter: 0.5, filterOn: false, covered: PerformFocus.covered(by: .flx10))
        #expect(!flx10.contains { $0.click }, "the FLX10 has every one of them: read-only")
        #expect(flx10.filter(\.on).map(\.text) == ["SYNC", "MASTER", "KEY LOCK", "LOOP 4"])
        #expect(PerformFocusText.beats(0.5) == "1/2")
    }

    private func frames(_ v: NSView) -> [String] {
        var out: [String] = []
        func walk(_ v: NSView, _ path: String) {
            for (i, s) in v.subviews.enumerated() where !s.isHidden { let p = "\(path)/\(i)\(type(of: s))"; out.append("\(p) \(s.frame)"); if !(s is NSTableView) { walk(s, p) } }   // a table reuses its row views in any order
        }
        walk(v, "")
        return out
    }

    private func find(_ v: NSView) -> PKScreenView? {
        if let s = v as? PKScreenView { return s }
        for c in v.subviews { if let s = find(c) { return s } }
        return nil
    }

    @Test(arguments: [2, 4, 6]) func foldingAndFocusGiveTheLanesRoomAndComeBack(decks: Int) async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            SummitFonts.register()
            let f = PerformFocus.shared, m = PerformModel.shared
            defer { f.hideOverride = nil; f.mixOverride = nil; ShellPrefs.collapsedOverride = nil; m.deckCount = 2 }
            for size in [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)] {
                f.hideOverride = false; f.mixOverride = false; ShellPrefs.collapsedOverride = nil
                try await PerformLayoutTests.load(decks)
                m.deckCount = decks
                let app = AppModel(route: Route(.perform), snapshot: true)
                app.library.apply(try UIQALibrary.payload(count: 200))
                let h = UIHost(size: size) { RootView().environment(app) }
                defer { h.close() }
                h.pump(1.2)
                let screen = try #require(h.window.contentView.flatMap(find))
                let height = screen.bounds.height
                let lane0 = screen.laneHeightNow, list0 = screen.listHeightNow, before = frames(screen)
                #expect(lane0 > 0)

                f.hideOverride = true
                h.pump(0.6)
                let gain = screen.laneHeightNow - lane0
                print("[mixfocus] \(decks) decks \(Int(size.height)): lanes \(lane0) → folded \(screen.laneHeightNow), list \(list0) → \(screen.listHeightNow), screen \(screen.bounds.size)")
                #expect(gain >= (decks == 2 ? 60 : decks == 4 ? 20 : 8), "\(decks) decks at \(size): folding gave the lanes \(gain) pt")
                #expect(abs(screen.listHeightNow - list0) <= CGFloat(decks), "folding goes to the lanes, the list keeps its height (\(list0) → \(screen.listHeightNow))")
                let shown = frames(screen)
                #expect(!shown.contains { $0.contains("PKMixerView") || $0.contains("PerformLiveFaderView") || $0.contains("PKPad ") }, "a control is still showing")
                #expect(shown.contains { $0.contains("PKDeckStateLine") })
                #expect(screen.bounds.contains(screen.lowerSlot.frame), "the list is off screen")

                f.mixOverride = true; ShellPrefs.collapsedOverride = true
                h.pump(0.8)
                print("[mixfocus] \(decks) decks \(Int(size.height)): both: lanes \(screen.laneHeightNow), list \(screen.listHeightNow), screen \(screen.bounds.size)")
                #expect(screen.bounds.width > 1500, "the sidebar didn't give its room")
                #expect(screen.laneHeightNow >= lane0 + gain)
                #expect(screen.listHeightNow <= max(PerformFocus.listHeight + CGFloat(decks), list0), "Mix focus keeps the list to five rows")
                if decks == 2 { #expect(screen.laneHeightNow * 2 >= height * 0.45, "two lanes take about half the screen: \(screen.laneHeightNow)") }
                #expect(screen.listHeightNow >= 100, "the list keeps its header and rows")
                #expect(screen.bounds.contains(screen.lowerSlot.frame), "the list is off screen")

                f.hideOverride = false; f.mixOverride = false; ShellPrefs.collapsedOverride = nil
                h.pump(0.8)
                #expect(screen.laneHeightNow == lane0)
                let after = frames(screen)
                #expect(after == before, "leaving both didn't put the layout back: \(Set(after).symmetricDifference(before).sorted().prefix(6))")
            }
        }
        }
    }

    @Test func mixFocusHidesTheSidebarAndPutsItBack() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            let f = PerformFocus.shared
            ShellPrefs.reset()
            defer { ShellPrefs.reset(); f.reload() }
            for was in [false, true] {
                ShellPrefs.collapsed = was
                f.setMix(true)
                #expect(f.mixOn && ShellPrefs.collapsed)
                #expect(FastPrefs.read(PerformFocus.mixKey) == true, "remembered across launches")
                f.setMix(false)
                #expect(!f.mixOn && ShellPrefs.collapsed == was, "the sidebar comes back as it was (\(was))")
            }
            f.hide = .hide
            #expect(FastPrefs.read(PerformFocus.controlsKey) == PerformFocus.Hide.hide.rawValue)
            f.toggleControls()
            #expect(f.hide == .show && !f.controlsHidden)
        }
        }
    }
}
}
