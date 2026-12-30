import Foundation
import Testing
@testable import Summit

/// [fixperf] Perform's header and panel state rules (QA perform-downloads #3, #7, #8).
@MainActor
@Suite struct PerformScreenPrefsTests {
    /// #7: snapshot params set state in memory and never write defaults.
    @Test func snapshotParamsDontWriteDefaults() {
        let d = UserDefaults.standard
        let keys = ["perform.fx.open"]
        let before = keys.map { d.object(forKey: $0) as? NSObject }
        let a = PerformSnapshotFlags(["fxopen"])
        let b = PerformSnapshotFlags(["fxclosed"])
        #expect(a.fxOpen == true)
        #expect(b.fxOpen == false)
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
