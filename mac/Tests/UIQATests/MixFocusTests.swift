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

    @Test func aLoopCutShortLightsTheKeyThatAskedForIt() {
        var deck = PerformDeckUI()
        #expect(!deck.isLooping(8) && !deck.isLooping(32))
        deck.loopBeats = 8; deck.loopAsked = 32
        #expect(deck.isLooping(32) && deck.isLooping(8) && !deck.isLooping(16))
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

    @Test(arguments: [2, 4]) func foldingAndFocusGiveTheLanesRoomAndComeBack(decks: Int) async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            SummitFonts.register()
            let f = PerformFocus.shared, m = PerformModel.shared
            defer { f.hideOverride = nil; f.mixOverride = nil; m.deckCount = 2 }
            for size in [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)] {
                f.hideOverride = false; f.mixOverride = false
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
                #expect(gain >= (decks == 2 ? 60 : 12), "\(decks) decks at \(size): folding gave the lanes \(gain) pt")
                #expect(screen.listHeightNow >= list0 - CGFloat(decks), "folding never shrinks the list (\(list0) → \(screen.listHeightNow))")
                let shown = frames(screen)
                #expect(!shown.contains { $0.contains("PKMixerView") || $0.contains("PerformLiveFaderView") }, "mixer or tempo slider still showing in EXT MIXER mode")
                #expect(shown.contains { $0.contains("PKPad ") }, "hot cue pads stay reachable in EXT MIXER mode")
                if let t = h.frame("perf.masterThin") {   // the master's level stays in sight, on the BEAT FX line
                    #expect(shown.contains { $0.contains("PerformLevelMeterView") } && shown.contains { $0.contains("PKFidelityMaster") }, "the thin master line has no meter or reading")
                    #expect(t.height <= 24 && t.maxX <= screen.convert(screen.bounds, to: nil).maxX + 1 && t.width > 200, "\(t)")
                } else { Issue.record("no master level while the mixer is folded") }
                #expect(screen.bounds.contains(screen.lowerSlot.frame), "the list is off screen")

                f.mixOverride = true
                h.pump(0.8)
                print("[mixfocus] \(decks) decks \(Int(size.height)): both: lanes \(screen.laneHeightNow), list \(screen.listHeightNow), screen \(screen.bounds.size)")
                #expect(screen.bounds.width > 1500, "the sidebar didn't give its room")
                #expect(screen.laneHeightNow >= lane0 + gain)
                #expect(screen.listHeightNow <= max(PerformFocus.listHeight + CGFloat(decks), list0), "Mix focus keeps the list to five rows")
                if decks == 2 { #expect(screen.laneHeightNow * 2 >= height * 0.45, "two lanes take about half the screen: \(screen.laneHeightNow)") }
                #expect(screen.listHeightNow >= 100, "the list keeps its header and rows")
                #expect(screen.bounds.contains(screen.lowerSlot.frame), "the list is off screen")

                f.hideOverride = false; f.mixOverride = false
                h.pump(0.8)
                #expect(screen.laneHeightNow == lane0)
                let after = frames(screen)
                #expect(after == before, "leaving both didn't put the layout back: \(Set(after).symmetricDifference(before).sorted().prefix(6))")
            }
        }
        }
    }

    /// Scrolling waveforms off: no lane views, the list takes their room (less what the taller overviews take), nothing is
    /// drawn for the lanes, the overview still seeks, every combination stays on screen, and back on restores every frame.
    @Test(arguments: [2, 4, 6]) func hidingTheScrollingWaveformsGivesTheListTheRoom(decks: Int) async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            SummitFonts.register()
            let f = PerformFocus.shared, m = PerformModel.shared
            #expect(PerformFocus.lanesUntouched, "a bare test process shows the lanes unless a test asks")
            defer { f.hideOverride = nil; f.mixOverride = nil; f.lanesOverride = nil; m.deckCount = 2 }
            for size in [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)] {
                f.hideOverride = false; f.mixOverride = false; f.lanesOverride = true
                try await PerformLayoutTests.load(decks)
                m.deckCount = decks
                let app = AppModel(route: Route(.perform), snapshot: true)
                app.library.apply(try UIQALibrary.payload(count: 200))
                let h = UIHost(size: size) { RootView().environment(app) }
                defer { h.close() }
                h.pump(1.2)
                let screen = try #require(h.window.contentView.flatMap(find))
                // What the lanes cost while a deck plays: lane frames built and this process's CPU time over 0.8 s.
                @MainActor func cost() -> (frames: Int, cpuMs: Double) {
                    func cpu() -> Double { var r = rusage(); getrusage(RUSAGE_SELF, &r); return Double(r.ru_utime.tv_sec + r.ru_stime.tv_sec) * 1000 + Double(r.ru_utime.tv_usec + r.ru_stime.tv_usec) / 1000 }
                    m.togglePlay(0)
                    h.pump(0.3)
                    let made = screen.waves.inputsMade, c = cpu()
                    h.pump(0.8)
                    let out = (screen.waves.inputsMade - made, cpu() - c)
                    m.togglePlay(0)
                    h.pump(0.3)
                    return out
                }
                let shownCost = cost()
                let lane0 = screen.laneHeightNow, list0 = screen.listHeightNow, before = frames(screen)
                let pairs = CGFloat((decks + 1) / 2)

                f.lanesOverride = false
                h.pump(0.8)
                let shown = frames(screen)
                #expect(!shown.contains { $0.contains("PKZoomLane") || $0.contains("PerformWaveLanesView") || $0.contains("PKZoomButtons") }, "a lane or its tools still show")
                let list1 = screen.listHeightNow
                let rows0 = Int((list0 - 92) / 28), rows1 = Int((list1 - 92) / 28)
                print("[mixfocus] \(decks) decks \(Int(size.height)) no lanes: list \(list0) → \(list1) pt (about \(rows0) → \(rows1) rows), lanes were \(lane0) pt each")
                let taller = PKDeckView.overviewHeight(four: decks >= 4, compact: false, tall: false) + (decks >= 4 ? 4 : 8)
                #expect(abs((list1 - list0) - (CGFloat(decks) * lane0 - pairs * taller)) <= CGFloat(decks) + 2, "the list didn't get the lanes' room: \(list0) → \(list1)")
                #expect(list1 > list0)
                #expect(screen.bounds.contains(screen.lowerSlot.frame))
                // Nothing is drawn for the lanes while a deck plays.
                let hiddenCost = cost()
                print("[mixfocus] \(decks) decks \(Int(size.height)) one deck playing 0.8 s: lanes shown \(shownCost.frames) lane frames, \(Int(shownCost.cpuMs)) ms CPU; hidden \(hiddenCost.frames) lane frames, \(Int(hiddenCost.cpuMs)) ms CPU")
                #expect(shownCost.frames > 0, "the shown lanes build frames (the counter works)")
                #expect(hiddenCost.frames == 0, "the hidden lanes still build frames")
                // The whole-track waveform is twice as tall and still seeks.
                var overview: PerformWaveView?
                @MainActor func walk(_ v: NSView) { if let w = v as? PerformWaveView, w.kind == .overview, w.deck == 0, !w.isHidden { overview = w }; v.subviews.forEach(walk) }
                walk(screen)
                let ov = try #require(overview)
                #expect(ov.frame.height == PKDeckView.overviewHeight(four: decks >= 4, compact: false, tall: true))
                let at = ov.convert(CGPoint(x: ov.bounds.width * 0.5, y: ov.bounds.midY), to: nil)
                for t in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                    let e = try #require(NSEvent.mouseEvent(with: t, location: at, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                            windowNumber: h.window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
                    if t == .leftMouseDown { ov.mouseDown(with: e) } else { ov.mouseUp(with: e) }
                }
                h.pump(0.5)
                let dur = m.decks[0].duration
                #expect(dur > 0 && abs(m.playhead[0] - dur / 2) < dur * 0.06, "a click in the middle of the overview seeks there: \(m.playhead[0]) of \(dur)")

                // With the controls folded: that room goes to the list too. Mix focus: the list is not cut to five rows.
                f.hideOverride = true
                h.pump(0.6)
                let list2 = screen.listHeightNow
                #expect(list2 > list1 && screen.bounds.contains(screen.lowerSlot.frame), "folding with no lanes goes to the list: \(list1) → \(list2)")
                f.mixOverride = true
                h.pump(0.8)
                print("[mixfocus] \(decks) decks \(Int(size.height)) no lanes: folded list \(list2), + focus \(screen.listHeightNow), screen \(screen.bounds.size)")
                #expect(screen.bounds.width > 1500 && abs(screen.listHeightNow - list2) <= 2, "Mix focus without lanes: the sidebar goes, the list stays whole")
                #expect(screen.bounds.contains(screen.lowerSlot.frame))

                f.hideOverride = false; f.mixOverride = false; f.lanesOverride = true
                h.pump(0.9)
                #expect(screen.laneHeightNow == lane0)
                let after = frames(screen)
                #expect(after == before, "showing the lanes again didn't put the layout back: \(Set(after).symmetricDifference(before).sorted().prefix(6))")
            }
        }
        }
    }

    @Test func mixFocusHidesTheSidebarOnPerformOnly() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            let f = PerformFocus.shared
            ShellPrefs.reset()
            let wasOn = ShellPrefs.onPerform
            defer { ShellPrefs.reset(); f.reload(); ShellPrefs.onPerform = wasOn }
            for own in [false, true] {   // the user's own sidebar: shown / hidden
                ShellPrefs.collapsed = own
                ShellPrefs.onPerform = true
                f.setMix(true)
                #expect(FastPrefs.read(PerformFocus.mixKey) == true, "remembered across launches")
                #expect(ShellPrefs.effectiveCollapsed, "Perform in focus: hidden")
                #expect(ShellPrefs.collapsed == own, "the user's own flag is never written")
                ShellPrefs.onPerform = false
                #expect(ShellPrefs.effectiveCollapsed == own, "Library and the rest: as the user left it")
                ShellPrefs.onPerform = true
                ShellPrefs.toggleCollapsed()   // Show sidebar, in focus
                #expect(!ShellPrefs.effectiveCollapsed && f.mixOn && ShellPrefs.collapsed == own, "Show sidebar opens it, focus stays")
                ShellPrefs.toggleCollapsed()
                #expect(ShellPrefs.effectiveCollapsed)
                ShellPrefs.toggleCollapsed()
                ShellPrefs.onPerform = false; ShellPrefs.onPerform = true
                #expect(ShellPrefs.effectiveCollapsed, "back on Perform: focus again")
                f.setMix(false)
                #expect(!f.mixOn && ShellPrefs.effectiveCollapsed == own && ShellPrefs.collapsed == own, "leaving focus: as before (\(own))")
            }
        }
        }
    }

    @Test func theControlsKeyNeverWritesTheSetting() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            let f = PerformFocus.shared
            defer { f.reload() }
            for setting in PerformFocus.Hide.allCases {
                f.reload(); f.hide = setting
                let stored: Int? = FastPrefs.read(PerformFocus.controlsKey)
                let rule = f.ruleHidden
                f.note(connected: false)
                f.toggleControls()
                #expect(f.controlsHidden == !rule, "the key flips what shows now")
                #expect(f.hide == setting && FastPrefs.read(PerformFocus.controlsKey) == stored, "…and leaves the setting alone")
                f.toggleControls()
                #expect(f.controlsHidden == rule && f.keyOverride == nil)
                f.toggleControls()
                f.note(connected: true)   // a controller is plugged in
                #expect(f.controlsHidden == !rule, "a controller coming keeps what the user chose by hand")
                f.hide = PerformFocus.Hide(rawValue: (setting.rawValue + 1) % 3)!
                #expect(f.keyOverride == nil, "choosing in Settings drops the key's override")
            }
        }
        }
    }

    /// D94. The cable drops: faders, EQ, crossfader and tempo at once, whatever the setting or the key said. Back: the
    /// setting again, unless the user chose by hand.
    @Test func aLostControllerBringsTheControlsUp() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            let f = PerformFocus.shared
            defer { f.reload() }
            for setting in PerformFocus.Hide.allCases {
                f.reload(); f.hide = setting
                f.note(connected: false)
                #expect(f.controlsHidden == (setting == .hide), "no controller yet: the setting alone")
                f.note(connected: true)
                f.note(connected: false)
                #expect(!f.controlsHidden, "\(setting): nothing to mix with after the cable dropped")
                f.toggleControls()
                #expect(f.controlsHidden, "the user can still hide them")
                f.toggleControls()
                f.note(connected: true)
                #expect(f.controlsHidden == PerformFocus.hidden(setting, connected: f.connected), "back: the setting")
                // shown by hand, then plugged in; hidden by hand, then unplugged
                f.reload(); f.hide = .hide
                f.note(connected: false); f.toggleControls(); f.note(connected: true)
                #expect(!f.controlsHidden, "shown by hand: a connect hid them again")
                f.note(connected: false); f.note(connected: true)
                #expect(!f.controlsHidden)
                f.reload(); f.hide = .show
                f.note(connected: true); f.toggleControls()
                #expect(f.controlsHidden)
                f.note(connected: false)
                #expect(!f.controlsHidden, "hidden by hand while it was there: it is gone now")
                // Stop audio is not a lost cable.
                f.reload(); f.hide = .hide
                f.note(connected: true); f.note(connected: false, audio: false); f.note(connected: false)
                #expect(f.controlsHidden)
            }
        }
        }
    }
}
}
