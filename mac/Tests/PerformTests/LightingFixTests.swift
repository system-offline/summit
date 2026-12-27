import Foundation
import simd
import PerformEngine
import Testing
@testable import Summit

/// [fixlight] Lighting QA round (mac/QA/lighting.md): logic that doesn't need a window.
@MainActor @Suite struct LightingFixTests {
    /// QA 18: double-click on the divider stores 0 (= the default), and what's shown is then the default for the
    /// window's width; a width the user chose (even 420 in a narrow window) is kept.
    @Test func panelResetShowsTheDefault() {
        #expect(LightScreen.panelShown(0, 1300) == LightScreen.panelDefault(1300))
        #expect(LightScreen.panelShown(0, 900) == LightScreen.panelDefault(900))
        #expect(LightScreen.panelDefault(900) == 300 && LightScreen.panelDefault(1300) == 420)
        #expect(LightScreen.panelShown(420, 990) == 420)        // was forced to 300
        #expect(LightScreen.panelShown(5000, 1300) == LightScreen.panelMax(1300))
        #expect(LightScreen.panelShown(100, 1300) == LightScreen.panelMin)   // [rig] 300 since the Rig tab
    }
}

extension LightingFixTests {
    /// QA 9: at any stage aspect a full-screen layout can give (the panel at its widest down to a wide window), the
    /// front-of-house shot keeps the whole truss and the speaker stacks in frame.
    @Test func stageShotKeepsTheRigInFrame() {
        let corners: [SIMD3<Float>] = [SIMD3(-6.35, 4.0, 0.9), SIMD3(6.35, 4.0, 0.9), SIMD3(-6.2, 0.02, 0.9), SIMD3(6.2, 0.02, 0.9),
                                       SIMD3(-6.65, 1.8, -1.6), SIMD3(6.65, 1.8, -1.6)]
        for aspect in stride(from: Float(0.9), through: 3.2, by: 0.05) {
            let vp = VizRenderer.shot(.frontOfHouse, aspect: aspect).viewProjection(aspect: aspect)
            for c in corners {
                let p = vp * SIMD4(c, 1)
                let x = p.x / p.w, y = p.y / p.w
                #expect(abs(x) <= 1 && abs(y) <= 1, "aspect \(aspect): \(c) at ndc (\(x), \(y)) is out of frame")
            }
        }
    }
}

extension LightingFixTests {
    /// QA 15: the monitor names the function ("Play / pause"), never its id ("toggle_play").
    @Test func monitorShowsFunctionNamesNotIds() throws {
        let json = #"[{"id":"toggle_play","kind":"button","deck":true,"param":"","en":"Play / pause","ja":"x","group":"transport"}]"#
        let actions = try JSONDecoder().decode([PerformEngine.ControllerAction].self, from: Data(json.utf8))
        #expect(CtlMonitorView.actionName("toggle_play", actions) == "Play / pause")
        #expect(CtlMonitorView.actionName("not_a_function", actions) == nil)
        #expect(CtlMonitorView.actionName(nil, actions) == nil)
    }

    /// P87: a full disk is said as such, in any language of the Mac.
    @Test func aFullDiskIsSaid() {
        let full: [NSError] = [NSError(domain: "AVFoundationErrorDomain", code: -11807), NSError(domain: NSCocoaErrorDomain, code: NSFileWriteOutOfSpaceError),
                               NSError(domain: "AVFoundationErrorDomain", code: -11800, userInfo: [NSUnderlyingErrorKey: NSError(domain: NSPOSIXErrorDomain, code: Int(ENOSPC))])]
        for e in full {
            #expect(SVPS.humanError("Encoder: \(SVPS.why(e) ?? "")").contains("disk is full"), "\(e)")
        }
        #expect(!SVPS.humanError("Encoder: \(SVPS.why(NSError(domain: "AVFoundationErrorDomain", code: -11800)) ?? "")").contains("disk"))
        #expect(SVPS.why(nil) == nil)
    }

    /// QA 10: a failed show video says what happened in words; the raw text never reaches the row.
    @Test func videoErrorsAreSentences() {
        for raw in ["Mux: chunk 40 unreadable", "Encoder: chunk 3 came out empty twice", "Audio: can't read", "Renderer: x", "weird"] {
            let h = SVPS.humanError(raw)
            #expect(!h.isEmpty && !h.contains("chunk") && !h.contains("Mux") && !h.contains(raw), "\(raw) → \(h)")
        }
    }
}

extension LightingFixTests {
    /// [looks] The show panel's line under the timeline named the motif twice when the show had no Ideas: once by
    /// itself, once as its first note. Saved shows are as they were; the line says it once.
    @Test func theMotifIsSaidOnce() {
        let m = LightMotif(name: "sweeping chase, green, on 8ths", why: "Motif: sweeping chase, green, on 8ths — straight four-on-the-floor (130 BPM)")
        let line = { (notes: [String]?) in (LightMotif.inNotes(m, notes) ? "" : m.title + " · ") + (notes?.first ?? "") }
        #expect(line([m.why]) == m.why)
        #expect(line(["Sections: model"]) == m.title + " · Sections: model")
        #expect(line(nil).hasPrefix(m.title))
        #expect(!LightMotif.inNotes(nil, [m.why]))
        #expect(m.explanation.components(separatedBy: "Motif: ").count == 2)
    }
}
