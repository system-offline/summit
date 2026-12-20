import Foundation
import Testing
@testable import Summit

/// [fixperf] Perform's header and panel state rules (QA perform-downloads #3, #7, #8).
@MainActor
@Suite struct PerformScreenPrefsTests {
    /// #3: the Controller panel is closed until a controller is connected, opens when one appears, and the user's own
    /// open / close is kept.
    @Test func controllerPanelFollowsTheControllerUntilTheUserChooses() {
        typealias P = PerformControllerPanelPref
        #expect(P.isOpen(.auto, present: false) == false, "closed by default with nothing connected")
        #expect(P.isOpen(.auto, present: true) == true)
        #expect(P.isOpen(.closed, present: true) == false, "the user's close is kept")
        #expect(P.isOpen(.open, present: false) == true, "the user's open is kept")
        #expect(P.choiceAfterPresenceChange(.closed, was: false, now: true) == .auto, "a controller appearing opens it")
        #expect(P.choiceAfterPresenceChange(.closed, was: true, now: true) == .closed)
        #expect(P.choiceAfterPresenceChange(.open, was: true, now: false) == .open)
        #expect(P.key != "perform.ctl", "the old key defaulted to open and was written by snapshots")
    }

    /// #7: snapshot params set state in memory and never write defaults.
    @Test func snapshotParamsDontWriteDefaults() {
        let d = UserDefaults.standard
        let keys = ["perform.ctl", PerformControllerPanelPref.key, "perform.fx.open"]
        let before = keys.map { d.object(forKey: $0) as? NSObject }
        let a = PerformSnapshotFlags(["ctl", "fxopen"])
        let b = PerformSnapshotFlags(["noctl", "fxclosed"])
        #expect(a.controllerPanel == true && a.fxOpen == true)
        #expect(b.controllerPanel == false && b.fxOpen == false)
        #expect(PerformSnapshotFlags([]) == PerformSnapshotFlags(["demo", "paused"]), "unrelated params set nothing")
        #expect(keys.map { d.object(forKey: $0) as? NSObject } == before)
    }

    /// #7 backstop: whatever a snapshot writes is put back at exit, keys it didn't touch are left alone.
    @Test func snapshotDefaultsGuardRestoresChangedKeys() throws {
        let name = "summit.fixperf.guard.\(UUID().uuidString)"
        let d = try #require(UserDefaults(suiteName: name))
        defer { d.removePersistentDomain(forName: name) }
        d.set(true, forKey: "kept")
        d.set(1, forKey: "changed")
        SnapshotDefaultsGuard.begin(d, domain: name)
        d.set(2, forKey: "changed")
        d.set("x", forKey: "added")
        d.removeObject(forKey: "kept")
        SnapshotDefaultsGuard.restore()
        #expect(d.integer(forKey: "changed") == 1)
        #expect(d.object(forKey: "added") == nil)
        #expect(d.bool(forKey: "kept") == true)
    }

    /// #8: a green light only for a real output device.
    @Test func outputLightIsNotGreenWithoutADevice() {
        #expect(PerformOutputLED.state(audioOn: true, device: nil, error: nil).on == false)
        #expect(PerformOutputLED.state(audioOn: true, device: "null", error: nil).on == false)
        #expect(PerformOutputLED.state(audioOn: true, device: "  ", error: nil).on == false)
        #expect(PerformOutputLED.state(audioOn: true, device: "MacBook Pro Speakers", error: nil).on == true)
        #expect(PerformOutputLED.state(audioOn: true, device: "X", error: "gone").busy == true)
        #expect(PerformOutputLED.state(audioOn: false, device: "X", error: nil).on == false)
    }
}
