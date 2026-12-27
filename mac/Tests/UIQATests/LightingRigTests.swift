import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// [rig] The Rig tab: a rig from nothing, addresses, undo, switching rigs while the lights run, and the light check.
/// Everything runs in the scratch lighting folder with no output.
extension UIQA {
@MainActor @Suite(.serialized) struct LightingRigTests {
    private struct Rigged { let app: AppModel; let host: UIHost; let rig: LightRigModel; let m: LightModel }

    private func with(_ size: CGSize = CGSize(width: 1512, height: 945), _ body: (Rigged) async throws -> Void) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            #expect(LightModel.dataDir.path.contains("summit-uiqa"), "not the scratch folder: \(LightModel.dataDir.path)")
            guard LightModel.dataDir.path.contains("summit-uiqa") else { return }
            let d = UserDefaults.standard
            let keep = ["light.panelWidth", "light.side", "light.view", "light.pixelBars", LightRigPrefs.key].map { ($0, d.object(forKey: $0)) }
            LightModel.outputLockedForTests = true
            let rig = LightRigModel.shared, m = LightModel.shared
            defer {
                rig.stopCheck()
                LightEnergy.shared.set(.off)
                m.turnOff()
                for (k, v) in keep { if let v { d.set(v, forKey: k) } else { d.removeObject(forKey: k) } }
                LightModel.outputLockedForTests = false
                m.useRig()
            }
            d.removeObject(forKey: "light.panelWidth"); d.set("rig", forKey: "light.side"); d.set("stage", forKey: "light.view")
            d.removeObject(forKey: LightRigPrefs.key); d.set(false, forKey: "light.pixelBars")
            let app = AppModel(route: Route(.lighting), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            m.app = nil   // an earlier suite's app, still alive, kept the undo steps
            m.attach(app)
            m.setOutput(.none)
            let h = UIHost(size: size) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.6)
            rig.load(); await rig.settle(); h.pump(0.2)
            try await body(Rigged(app: app, host: h, rig: rig, m: m))
            #expect(m.output == .none, "a test chose an output")
        }
    }

    /// One user action done: its undo step is closed, as the end of its event does in the app. (With other suites in the
    /// process a run-loop pass didn't always end the step, and two actions became one undo.)
    private func step(_ r: Rigged) {
        r.host.pump(0.05)
        let u = r.app.lightUndo
        while u.groupingLevel > 0 { u.endUndoGrouping() }
    }

    private func newRig(_ r: Rigged) async -> String {
        let n = "Test club \(UUID().uuidString.prefix(6))"
        #expect(r.rig.create(n, copy: false), "\(r.rig.error ?? "")")
        return n
    }

    private func profile(_ r: Rigged, _ id: String) throws -> Lighting.FixtureProfile { try #require(r.rig.profiles.first { $0.id == id }) }

    @Test func aRigFromNothing() async throws {
        try await with { r in
            let n = await newRig(r)
            #expect(r.rig.name == n && r.rig.doc?.fixtures.isEmpty == true)
            #expect(!r.rig.create(n, copy: false), "the same name twice")
            r.rig.error = nil
            r.rig.add(try profile(r, "generic-rgbw-par"), mode: nil, count: 6)
            await r.rig.settle(); step(r)
            r.rig.add(try profile(r, "generic-led-bar"), mode: nil, count: 3)
            await r.rig.settle(); step(r)
            r.rig.add(try profile(r, "generic-moving-head-wash"), mode: nil, count: 2)
            await r.rig.settle(); step(r)
            let d = try #require(r.rig.doc)
            #expect(r.rig.error == nil && d.fixtures.count == 11, "\(r.rig.error ?? "")")
            #expect(LightRigFile.conflicts(d).isEmpty)
            #expect(d.groups.first { $0.name == "wedges" }?.fixtures.count == 8 && d.groups.first { $0.name == "bars" }?.fixtures.count == 3, "shows find the new lights")
            #expect(Set(d.fixtures.map { "\($0.position ?? [])" }).count == 11, "two lights on one spot")

            // A clash, its fix, and undo / redo.
            let a = d.fixtures[0], b = d.fixtures[1]
            r.rig.patch(b, address: a.address); await r.rig.settle(); step(r)
            #expect(LightRigFile.conflicts(try #require(r.rig.doc)).count == 2)
            r.rig.fixAddresses(); await r.rig.settle(); step(r)
            #expect(LightRigFile.conflicts(try #require(r.rig.doc)).isEmpty)
            #expect(r.rig.fixture(a.id)?.address == a.address, "only the later light moves")
            let fixed = r.rig.fixture(b.id)?.address
            r.app.lightUndo.undo(); step(r)
            #expect(r.rig.fixture(b.id)?.address == a.address, "undo puts the clash back")
            r.app.lightUndo.redo(); step(r)
            #expect(r.rig.fixture(b.id)?.address == fixed)

            // Dragged across the row, the chase order follows.
            r.rig.move(a.id, x: 6, z: 2); await r.rig.settle(); step(r)
            #expect(r.rig.doc?.groups.first { $0.name == "wedges" }?.fixtures.last == a.id)
        }
    }

    @Test func theCheckLightsOneLightAndLeavesNothingBehind() async throws {
        try await with { r in
            _ = await newRig(r)
            r.rig.add(try profile(r, "generic-rgbw-par"), mode: nil, count: 4)
            await r.rig.settle(); step(r)
            LightEnergy.shared.set(.high)
            r.m.runSnapshotScript("on")
            #expect(r.m.isOn, "\(r.m.lastError ?? "")")
            let before = r.m.liveSource?.venue.fixtures.count
            #expect(before == 4, "lighting runs the chosen rig")
            var buf: [LightFixture] = []
            @MainActor func lit() async -> [UInt32] {
                try? await Task.sleep(for: .milliseconds(150))
                let n = r.m.fixtures(into: &buf)
                return buf.prefix(n).filter { $0.intensity > 0.9 }.map(\.id)
            }
            r.rig.startCheck(from: r.rig.doc?.fixtures.first?.id)
            let order = try #require(r.rig.check?.order)
            for (i, id) in order.enumerated() {
                do { let on = await lit(); #expect(on == [id], "light \(i + 1) of the check") }
                if i == 1 {   // "another one lit": the two swap addresses
                    let (x, y) = (r.rig.fixture(id)!.address, r.rig.fixture(order[2])!.address)
                    r.rig.swapCurrent(with: order[2]); await r.rig.settle(); step(r)
                    #expect(r.rig.fixture(id)?.address == y && r.rig.fixture(order[2])?.address == x)
                    do { let on = await lit(); #expect(on == [id], "the check goes on after the swap") }
                }
                r.rig.answer(i != 2)
            }
            #expect(r.rig.check?.finished == true && r.rig.check?.results[order[2]] == false)
            do { let on = await lit(); #expect(on.isEmpty, "a light stayed on after the last step") }
            r.rig.startCheck(); _ = await lit()
            r.rig.deckPlaying(true)
            #expect(r.rig.check?.darkens == false, "music starting gives the other lights back")
            r.m.screenDisappeared()
            #expect(r.rig.check == nil, "leaving the screen ends the check")
            do { let on = await lit(); #expect(on.isEmpty) }
            r.m.screenAppeared()

            // The Enttec carries one DMX line: the check says when a light is on another.
            #expect(LightRigFile.reaches(.enttec("/dev/x", universe: 0), universe: 0) && !LightRigFile.reaches(.enttec("/dev/x", universe: 0), universe: 1))
            #expect(LightOutputChoice.enttec("/dev/x", universe: 1).engineOutput == .enttec(port: "/dev/x", universe: 1))

            // The aim reaches the live stage; switching rigs keeps lighting running (no restart).
            let f = try #require(r.rig.doc?.fixtures.first)
            r.rig.aim(f, .crowd); await r.rig.settle(); step(r)
            #expect(LightAim.of(r.m.liveSource?.venue.fixtures.first?.aim) == .crowd, "the live stage ignores the aim")
            let frames = r.m.liveLighting?.frame().frames ?? 0
            r.rig.choose("MAIN")
            try? await Task.sleep(for: .milliseconds(100))
            #expect(r.m.isOn && (r.m.liveLighting?.frame().frames ?? 0) >= frames, "switching rigs restarted lighting")
            #expect(r.m.venue?.name == "MAIN")
        }
    }

    @Test(arguments: [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)])
    func nothingJumpsOrLeavesThePanel(_ size: CGSize) async throws {
        try await with(size) { r in
            guard r.rig.doc?.fixtures.isEmpty == false else { print("LightingRigTests: no MAIN venue to copy; skipped"); return }
            let ids = ["light.rig.pick", "light.rig.check", "light.rig.plan", "light.rig.slot", "light.rig.add"]
            for w in [LightScreen.panelMin, 0] {
                UserDefaults.standard.set(w, forKey: "light.panelWidth")
                @MainActor func frames() async -> [String: CGRect] {
                    for _ in 0..<6 { r.host.pump(0.04); try? await Task.sleep(for: .milliseconds(10)) }
                    return Dictionary(uniqueKeysWithValues: ids.compactMap { id in r.host.frame(id).map { (id, $0) } })
                }
                let idle = await frames()
                #expect(idle.count == ids.count, "missing: \(ids.filter { idle[$0] == nil })")
                let panel = try #require(r.host.frame("light.panel"))
                #expect(UIGeometry.outside(idle, bounds: panel).isEmpty, "outside the panel at \(w): \(idle) / \(panel)")
                LightEnergy.shared.set(.high); r.m.runSnapshotScript("on")
                r.rig.startCheck()
                let checking = await frames()
                for id in ids where id != "light.rig.check" { #expect(checking[id] == idle[id], "\(id) moved when the check started") }
                r.rig.stopCheck()
            }
        }
    }

    /// Lighting off and on hands the decks' grids over again (the shows fell back to their own clock); decks C / D too.
    @Test func gridFollowSurvivesOffAndOn() async throws {
        try await with { r in
            LightEnergy.shared.set(.high); r.m.runSnapshotScript("on"); r.m.refresh()
            #expect(r.m.gridFollow.count > 0)
            r.m.turnOff()
            #expect(r.m.gridFollow.isEmpty)
            r.m.turnOn(); r.m.refresh()
            #expect(r.m.gridFollow.count > 0, "the grids weren't handed over after lighting came back")
            r.m.turnOff()
            r.m.followDeckGrid(3, trackID: "t3")
            #expect(r.m.userGridDecks[3] == "t3", "deck D's grid is ignored")
        }
    }

    // MARK: round 2

    /// Stopping Perform's audio must not turn the lights off: they hold a look, and the next engine gets them back.
    @Test func lightsHoldWhenTheAudioStops() async throws {
        try await with { r in
            let perf = PerformModel.shared
            LightEnergy.shared.set(.high); r.m.runSnapshotScript("on"); r.m.refresh()
            #expect(r.m.isOn)
            var buf: [LightFixture] = []
            @MainActor func lit() -> Int { let n = r.m.fixtures(into: &buf); return buf.prefix(n).filter { $0.intensity > 0.3 }.count }
            weak var old = perf.engine
            let frames = r.m.liveLighting?.frame().frames ?? 0
            perf.stopAudio()
            #expect(perf.engine == nil)
            r.m.refresh()
            try? await Task.sleep(for: .milliseconds(400))
            #expect(r.m.isOn && r.m.holding, "the lights went off with the audio: \(r.m.lastError ?? "")")
            #expect(lit() == r.m.venue?.fixtures.count, "the rig is dark: \(lit()) lit")
            #expect((r.m.liveLighting?.frame().frames ?? 0) > frames, "the lighting thread was restarted")
            #expect(old == nil, "the old engine (and the sound card) is still held")
            // Steady: no motion or strobe while holding.
            let a = buf.map(\.intensity)
            try? await Task.sleep(for: .milliseconds(150)); _ = lit()
            #expect(zip(a, buf.map(\.intensity)).allSatisfy { abs($0 - $1) < 0.02 })
            r.m.refresh(); r.host.pump(0.2)
            #expect(r.m.darkText?.contains("hold") == true, "nothing says why the lights stay on")

            perf.startAudio(); r.m.refresh()
            try? await Task.sleep(for: .milliseconds(200))
            #expect(r.m.isOn && r.m.liveSource != nil && r.m.engineIsPerforms, "the new engine didn't get the lights")
            #expect(lit() > 0, "dark between the audio coming back and the first track")
            // Off while holding is off, and stays off.
            perf.stopAudio(); r.m.refresh()
            #expect(r.m.holding)
            r.m.turnOff(); r.m.refresh()
            #expect(!r.m.isOn && !r.m.holding && lit() == 0)
        }
    }

    /// A pseudo-terminal stands in for the Enttec (a real serial device to the engine, no hardware).
    private final class FakeEnttec: @unchecked Sendable {
        let link = NSTemporaryDirectory() + "summit-fake-enttec-\(UUID().uuidString.prefix(8))"
        private var master: Int32 = -1
        private let lock = NSLock()
        private var _bytes = 0
        var bytes: Int { lock.lock(); defer { lock.unlock() }; return _bytes }
        func plug() {
            master = posix_openpt(O_RDWR | O_NOCTTY)
            grantpt(master); unlockpt(master)
            try? FileManager.default.removeItem(atPath: link)
            try? FileManager.default.createSymbolicLink(atPath: link, withDestinationPath: String(cString: ptsname(master)))
            let fd = master
            Thread.detachNewThread { [self] in
                var b = [UInt8](repeating: 0, count: 4096)
                while true { let n = read(fd, &b, 4096); if n <= 0 { return }; lock.lock(); _bytes += n; lock.unlock() }
            }
        }
        func unplug() { try? FileManager.default.removeItem(atPath: link); close(master) }
    }

    @Test func aLostOutputSaysSoWhereTheUserLooks() async throws {
        try await with { r in
            let fake = FakeEnttec(); fake.plug()
            LightEnergy.shared.set(.high); r.m.runSnapshotScript("on")
            @MainActor func wait(_ s: Double = 4, _ ok: @MainActor () -> Bool) async -> Bool {
                let t0 = Date()
                while Date().timeIntervalSince(t0) < s { r.m.refresh(); r.host.pump(0.03); if ok() { return true }; try? await Task.sleep(for: .milliseconds(30)) }
                return false
            }
            r.m.setOutput(.enttec(fake.link, universe: 0))
            defer { r.m.setOutput(.none); fake.unplug() }
            let sent = await wait { fake.bytes > 5000 && r.m.outputOK }
            #expect(sent, "no DMX frames reached the simulated adapter: \(r.m.outputError ?? "")")
            #expect(r.m.outputNotice == nil)
            let before = ["light.toolbar", "light.deckRow", "light.stageColumn", "light.status"].map { r.host.frame($0) }
            fake.unplug()
            let lost = await wait { r.m.outputNotice != nil }
            #expect(lost, "the lost output is only in the status line")
            let f0 = r.m.liveLighting?.frame().frames ?? 0
            try? await Task.sleep(for: .milliseconds(1000))
            let ran = (r.m.liveLighting?.frame().frames ?? 0) - f0
            #expect(ran >= 40, "the show stalls while the adapter is gone: \(ran) frames in a second")
            step(r)
            #expect(r.host.frame("light.notice") != nil, "the stage doesn't show it")
            #expect(["light.toolbar", "light.deckRow", "light.stageColumn", "light.status"].map { r.host.frame($0) } == before, "the notice moved the screen")
            if let d = ProcessInfo.processInfo.environment["STAGE_DUMP"] { r.host.savePNG(d + "/notice-lighting.png") }
            r.m.outputNoticeDismissed = true
            #expect(r.m.outputNotice == nil)
            r.m.reopenOutput()   // still gone: asked for by the user, so it says so again
            #expect(r.m.outputNotice != nil)
            r.app.router.go(.perform); r.host.pump(0.6)
            #expect(r.host.frame("perform.lightNotice") != nil, "Perform doesn't show it")
            if let d = ProcessInfo.processInfo.environment["STAGE_DUMP"] { r.host.savePNG(d + "/notice-perform.png") }
            fake.plug()
            r.m.reopenOutput()
            let back = await wait { r.m.outputError == nil && r.m.outputOK }
            #expect(back && r.m.outputNotice == nil, "still lost after Reopen: \(r.m.outputError ?? "")")
        }
    }

    /// P22: an output that doesn't open leaves the lights on the one that works.
    @Test func anOutputThatDoesntOpenLeavesTheRunningOne() async throws {
        try await with { r in
            let fake = FakeEnttec(); fake.plug()
            r.m.runSnapshotScript("on")
            r.m.setOutput(.enttec(fake.link, universe: 0))
            defer { r.m.setOutput(.none); fake.unplug() }
            @MainActor func sends() async -> Bool {
                let n = fake.bytes, t0 = Date()
                while Date().timeIntervalSince(t0) < 3 { r.m.refresh(); r.host.pump(0.03); if fake.bytes > n + 2000 { return true }; try? await Task.sleep(for: .milliseconds(20)) }
                return false
            }
            #expect(await sends())
            r.m.setOutput(.enttec(NSTemporaryDirectory() + "summit-no-such-adapter", universe: 0))
            #expect(r.m.output == .enttec(fake.link, universe: 0), "\(r.m.output)")
            #expect(await sends(), "the working output went dark")
            #expect(r.m.outputOK && r.m.outputNotice == nil)
            #expect(r.app.toasts.current?.isError == true)
        }
    }

    @Test func everyRigCanGoBackToItsOriginal() async throws {
        try await with { r in
            guard let first = r.rig.doc?.fixtures.first else { print("LightingRigTests: no MAIN venue to copy; skipped"); return }
            let file = LightRigFile.file("MAIN"), original = try Data(contentsOf: file)
            try? FileManager.default.removeItem(at: LightRigFile.original("MAIN"))
            defer { try? original.write(to: file); try? FileManager.default.removeItem(at: LightRigFile.original("MAIN")) }
            #expect(!LightRigFile.canRestore("MAIN"))
            r.rig.move(first.id, x: 1.5, z: 3); await r.rig.settle(); step(r)
            r.rig.move(first.id, x: 2.5, z: 3); await r.rig.settle(); step(r)
            #expect(try Data(contentsOf: LightRigFile.original("MAIN")) == original, "the first state is the one kept")
            #expect(LightRigFile.canRestore("MAIN") && !LightRigFile.names().contains("originals"))
            r.rig.restoreOriginal(); step(r)
            #expect(try Data(contentsOf: file) == original && r.rig.fixture(first.id)?.position == first.position)
            r.app.lightUndo.undo(); step(r)
            #expect(r.rig.fixture(first.id)?.position?.first == 2.5, "restoring can be undone")

            // Rename and delete: not the rig in use, not MAIN; both undoable.
            let a = await newRig(r)
            #expect(!r.rig.rename(a, to: "x") && !r.rig.rename(a, to: nil), "the rig in use")
            r.rig.choose("MAIN")
            #expect(!r.rig.rename("MAIN", to: nil))
            let b = a + " renamed"
            #expect(r.rig.rename(a, to: b) && r.rig.names.contains(b) && !r.rig.names.contains(a) && LightRigFile.load(b)?.name == b)
            step(r)   // its own undo step, as two clicks are
            #expect(r.rig.rename(b, to: nil) && !r.rig.names.contains(b))
            r.app.lightUndo.undo(); step(r)
            #expect(r.rig.names.contains(b), "undo brings a deleted rig back")
            r.app.lightUndo.undo(); step(r)
            #expect(r.rig.names.contains(a) && !r.rig.names.contains(b), "undo renames it back")
        }
    }

    /// A build dragged past the start or the end stays in the track, whole, on the bar lines.
    @Test func buildsStayInsideTheTrack() {
        #expect(LightTimeline.inside(-6, 2, lo: -1, hi: 100, bar: 4) == (2, 10))
        #expect(LightTimeline.inside(96, 106, lo: 0, hi: 100, bar: 4) == (88, 98))
        #expect(LightTimeline.inside(8, 16, lo: 0, hi: 100, bar: 4) == (8, 16))
        #expect(LightTimeline.inside(-4, 110, lo: 0, hi: 100, bar: 4) == (0, 114))
    }

    /// Blackout and master changed elsewhere (a control surface goes straight to the engine) show on the screen.
    @Test func theScreenFollowsTheControlSurface() async throws {
        try await with { r in
            LightEnergy.shared.set(.high); r.m.runSnapshotScript("on"); r.m.refresh()
            let was = r.m.master
            defer { r.m.setBlackout(false); r.m.setMaster(was) }
            r.m.setMaster(1)
            try? await Task.sleep(for: .milliseconds(700)); r.m.refresh()
            try r.m.liveLighting?.setMaster(0.4); try r.m.liveLighting?.setBlackout(true)
            try? await Task.sleep(for: .milliseconds(150)); r.m.refresh()
            #expect(r.m.blackout && abs(r.m.master - 0.4) < 0.01, "the screen says \(r.m.master), blackout \(r.m.blackout)")
        }
    }

    @Test func fourTabsFitTheNarrowestPanel() {
        let t = LSegmented(["Tracks", "Shows", "Pixel bars", "Rig"])
        #expect(t.idealWidth + 2 * Tokens.s3 <= LightScreen.panelMin, "tabs need \(t.idealWidth)")
    }

    @Test func theStageRunsAtTheLightsRate() {
        #expect(VizStageView.rate(cap: nil, cameraMoving: false).maximum == 60)
        #expect(VizStageView.rate(cap: nil, cameraMoving: true).maximum == 120)
        #expect(VizStageView.rate(cap: 12, cameraMoving: true).maximum == 12)
    }
}
}
