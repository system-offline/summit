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
            await r.rig.settle()
            r.rig.add(try profile(r, "generic-led-bar"), mode: nil, count: 3)
            await r.rig.settle()
            r.rig.add(try profile(r, "generic-moving-head-wash"), mode: nil, count: 2)
            await r.rig.settle()
            let d = try #require(r.rig.doc)
            #expect(r.rig.error == nil && d.fixtures.count == 11, "\(r.rig.error ?? "")")
            #expect(LightRigFile.conflicts(d).isEmpty)
            #expect(d.groups.first { $0.name == "wedges" }?.fixtures.count == 8 && d.groups.first { $0.name == "bars" }?.fixtures.count == 3, "shows find the new lights")
            #expect(Set(d.fixtures.map { "\($0.position ?? [])" }).count == 11, "two lights on one spot")

            // A clash, its fix, and undo / redo.
            let a = d.fixtures[0], b = d.fixtures[1]
            r.rig.patch(b, address: a.address); await r.rig.settle()
            #expect(LightRigFile.conflicts(try #require(r.rig.doc)).count == 2)
            r.rig.fixAddresses(); await r.rig.settle()
            #expect(LightRigFile.conflicts(try #require(r.rig.doc)).isEmpty)
            #expect(r.rig.fixture(a.id)?.address == a.address, "only the later light moves")
            let fixed = r.rig.fixture(b.id)?.address
            r.app.undoManager.undo(); r.host.pump(0.05)
            #expect(r.rig.fixture(b.id)?.address == a.address, "undo puts the clash back")
            r.app.undoManager.redo(); r.host.pump(0.05)
            #expect(r.rig.fixture(b.id)?.address == fixed)

            // Dragged across the row, the chase order follows.
            r.rig.move(a.id, x: 6, z: 2); await r.rig.settle()
            #expect(r.rig.doc?.groups.first { $0.name == "wedges" }?.fixtures.last == a.id)
        }
    }

    @Test func theCheckLightsOneLightAndLeavesNothingBehind() async throws {
        try await with { r in
            _ = await newRig(r)
            r.rig.add(try profile(r, "generic-rgbw-par"), mode: nil, count: 4)
            await r.rig.settle()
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
                    r.rig.swapCurrent(with: order[2]); await r.rig.settle()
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
            r.rig.aim(f, .crowd); await r.rig.settle()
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

    @Test func fourTabsFitTheNarrowestPanel() {
        let t = LSegmented(["Tracks", "Light shows", "Pixel bars", "Rig"])
        #expect(t.idealWidth + 2 * Tokens.s3 <= LightScreen.panelMin, "tabs need \(t.idealWidth)")
    }

    @Test func theStageRunsAtTheLightsRate() {
        #expect(VizStageView.rate(cap: nil, cameraMoving: false).maximum == 60)
        #expect(VizStageView.rate(cap: nil, cameraMoving: true).maximum == 120)
        #expect(VizStageView.rate(cap: 12, cameraMoving: true).maximum == 12)
    }
}
}
