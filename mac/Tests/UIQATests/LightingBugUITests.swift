import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// Lighting bug round (the D rows) on the real screen, in the scratch lighting folder with no output.
extension UIQA {
@MainActor @Suite(.serialized) struct LightingBugUITests {
    private func with(side: String = "tracks", _ body: (AppModel, UIHost, LightModel) async throws -> Void) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            #expect(LightModel.dataDir.path.contains("summit-uiqa"), "not the scratch folder: \(LightModel.dataDir.path)")
            guard LightModel.dataDir.path.contains("summit-uiqa") else { return }
            let d = UserDefaults.standard
            let keep = ["light.panelWidth", "light.side", "light.view", "light.pixelBars", "light.keptOff", LightRigPrefs.key].map { ($0, d.object(forKey: $0)) }
            let m = LightModel.shared
            LightModel.outputLockedForTests = true
            defer {
                m.turnOff()
                for (k, v) in keep { if let v { d.set(v, forKey: k) } else { d.removeObject(forKey: k) } }
                LightModel.outputLockedForTests = false
                m.selectedID = nil
                m.useRig()
            }
            d.removeObject(forKey: "light.panelWidth"); d.set(side, forKey: "light.side"); d.set("stage", forKey: "light.view")
            d.removeObject(forKey: LightRigPrefs.key); d.set(false, forKey: "light.pixelBars")
            let app = AppModel(route: Route(.lighting), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            m.app = nil
            m.attach(app)
            m.setOutput(.none)
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.6)
            try await body(app, h, m)
        }
    }

    private func step(_ app: AppModel, _ h: UIHost) {
        h.pump(0.05)
        while app.lightUndo.groupingLevel > 0 { app.lightUndo.endUndoGrouping() }
    }

    /// A small show; `edited` = changed by hand in the timeline.
    private func show(_ id: String, edited: Bool, bpm: Double = 120) -> Data {
        let edit = edited ? #","edit":{"version":1,"parent":0,"edited_at":1,"base_generator":"summit-autoscript","base_seed":1,"base_style":"club","ops":1}"# : ""
        return Data(#"{"version":1,"meta":{"track_id":"\#(id)","title":"T","bpm":\#(bpm),"duration_ms":120000,"generator":"summit-autoscript","style":"club","seed":1},"timebase":"beats","sections":[{"start":0,"end":64,"kind":"intro","label":"Intro","energy":0.4,"why":""},{"start":64,"end":240,"kind":"drop","label":"Drop","energy":1,"why":""}],"tracks":[{"group":"wedges","cues":[{"start":0,"end":240,"intensity":1,"color":{"r":255,"g":0,"b":0}}]}]\#(edit)}"#.utf8)
    }

    // L20
    @Test func offStaysOffUntilTurnedOn() async throws {
        try await with { app, h, m in
            LightModel.keptOff = false
            m.autoOn(); h.pump(0.1)
            #expect(m.isOn, "never turned off: the lights come on with the decks")
            m.toggle(); h.pump(0.1)
            #expect(!m.isOn && LightModel.keptOff)
            m.autoOn(); h.pump(0.1)
            #expect(!m.isOn, "a deck turned the lights on again")
            m.toggle(); h.pump(0.1)
            #expect(m.isOn && !LightModel.keptOff)
        }
    }

    // D135, D136
    @Test func aClickOnTheTimelineOnlyLooks() async throws {
        try await with { app, h, m in
            LightShowFiles.write("t0", show("t0", edited: false))
            defer { LightShowFiles.write("t0", nil) }
            m.updateShow("t0")
            m.selectedID = "t0"
            for _ in 0..<40 { h.pump(0.04); try? await Task.sleep(for: .milliseconds(15)) }
            let lanes = try #require(LightFit.find(LightLanesView.self, in: h.window.contentView!).first, "no timeline")
            let rep = try #require(lanes.rep)
            let size = lanes.bounds.size
            let before = LightShowFiles.data("t0")
            let y = size.height / CGFloat(4) / 2   // the Sections lane
            // a shaky click: 6 pt between press and release
            var d = LightLanesDrag(mode: rep.press(CGPoint(x: 200, y: y), size), x0: 200, x: 206)
            #expect(rep.draftX(d, size) == nil, "a shaky click drafts a build")
            rep.end(d, CGPoint(x: 206, y: y), size)
            h.pump(0.1)
            #expect(LightShowFiles.data("t0") == before, "a shaky click added a build")
            #expect(h.frame("light.tl.moment") != nil)
            // a real drag still draws one
            d.x = 420
            #expect(rep.draftX(d, size) != nil)
            // no deck holds the track: no way to move one in the menu
            #expect(!rep.menu(CGPoint(x: 200, y: y), size).contains { if case .action(let t, _, _, _, _) = $0 { t.contains("Move deck") } else { false } })
        }
    }

    /// P62: a batch that finishes another track's show leaves the timeline, and the moment picked in it, alone.
    @Test func anotherTracksShowLeavesTheTimelineAlone() async throws {
        try await with { app, h, m in
            for i in ["t0", "t1"] { LightShowFiles.write(i, show(i, edited: false)); m.updateShow(i) }
            defer { for i in ["t0", "t1"] { LightShowFiles.write(i, nil); m.updateShow(i) } }
            @MainActor func settle() async { for _ in 0..<30 { h.pump(0.03); try? await Task.sleep(for: .milliseconds(15)) } }
            m.selectedID = "t0"
            await settle()
            let n = LightTimeline.loads
            m.updateShow("t1")
            await settle()
            #expect(LightTimeline.loads == n, "read again, which clears the picked moment")
            m.updateShow("t0")
            await settle()
            #expect(LightTimeline.loads == n + 1, "its own show is read again")
        }
    }

    /// P86: color sets that couldn't be saved don't look saved, and a damaged file is said.
    @Test func colorSetsThatCantBeSavedSaySo() async throws {
        try await with { app, h, m in
            let cs = LColorSets.shared, file = LightModel.dataDir.appendingPathComponent("colorsets.json")
            let fm = FileManager.default, was = try? Data(contentsOf: file)
            let aside = LightModel.dataDir.appendingPathComponent("colorsets.damaged.json")
            defer {
                try? fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: LightModel.dataDir.path)
                try? fm.removeItem(at: file); try? fm.removeItem(at: aside)
                try? was?.write(to: file); cs.load()
            }
            try? fm.removeItem(at: file)
            cs.load()
            let before = cs.sets
            var new = before; new[0].name = "Changed"
            try fm.setAttributes([.posixPermissions: 0o555], ofItemAtPath: LightModel.dataDir.path)
            #expect(!cs.save(new))
            #expect(cs.sets == before && app.toasts.current?.isError == true, "\(app.toasts.current?.message ?? "nothing said")")
            try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: LightModel.dataDir.path)
            #expect(cs.save(new) && cs.sets[0].name == "Changed")
            try Data("{ damaged".utf8).write(to: file)
            app.toasts.dismiss()
            cs.load()
            #expect(app.toasts.current?.message.contains("colorsets.damaged.json") == true)
            #expect(cs.save(new))
            #expect(try Data(contentsOf: aside) == Data("{ damaged".utf8))
        }
    }

    // D139, D143 (the shared part), D141
    @Test func handEditedShowsAreNeverReplacedSilently() async throws {
        try await with { app, h, m in
            let mine = show("t0", edited: true), other = show("t1", edited: true)
            LightShowFiles.write("t0", mine); LightShowFiles.write("t1", other)
            defer { for i in ["t0", "t1"] { LightShowFiles.write(i, nil); m.updateShow(i)
                try? FileManager.default.removeItem(at: LightModel.showsDir.appendingPathComponent("\(i).versions")) } }
            m.updateShow("t0"); m.updateShow("t1")
            #expect(LightShowFiles.isEdited(track: "t0") && !LightShowFiles.isEdited(show("t0", edited: false)))

            m.generate(["t0", "t1"])
            #expect(m.jobs.isEmpty && LightShowFiles.data("t0") == mine && LightShowFiles.data("t1") == other)
            #expect(app.toasts.current?.message.contains("by hand") == true, "\(app.toasts.current?.message ?? "no message")")

            // A new show made for one track by name: active, the edited one archived.
            let e = try Engine(.null)
            let gen = LightModel.showsDir.appendingPathComponent("t0.generated.json")
            let started = Date()
            try show("t0", edited: false, bpm: 125).write(to: gen)
            try await LightModel.adoptGenerated("t0", since: started, replacing: mine, with: e.lighting)
            #expect(!LightShowFiles.isEdited(track: "t0"))
            let v = LightShowFiles.versions("t0")
            #expect(v.first?.edited == true, "the edited show isn't among the earlier versions")

            // Its menu brings it back, and undo takes that back.
            let made = LightShowFiles.data("t0")
            m.updateShow("t0")
            m.restoreVersion("t0", try #require(v.first)); step(app, h)
            #expect(LightShowFiles.isEdited(track: "t0"))
            app.lightUndo.undo(); step(app, h)
            #expect(LightShowFiles.data("t0") == made)

            // Edited while the new one was being made: the edit stays.
            LightShowFiles.write("t1", show("t1", edited: true, bpm: 126))
            try show("t1", edited: false).write(to: LightModel.showsDir.appendingPathComponent("t1.generated.json"))
            await #expect(throws: LightError.self) { try await LightModel.adoptGenerated("t1", since: started, replacing: other, with: e.lighting) }
            #expect(LightShowFiles.data("t1") == show("t1", edited: true, bpm: 126))
            try? FileManager.default.removeItem(at: LightModel.showsDir.appendingPathComponent("t1.generated.json"))

            // Removed: archived, and the message's Undo brings back this show and leaves a later action alone.
            let t1 = LightShowFiles.data("t1")
            m.updateShow("t1")   // (the first scan of the folder may have ended after the files were written)
            m.remove(["t1"]); step(app, h)
            #expect(LightShowFiles.data("t1") == nil && LightShowFiles.versions("t1").first?.edited == true)
            var otherUndone = false
            app.lightUndo.registerUndo(withTarget: app) { _ in otherUndone = true }
            step(app, h)
            app.toasts.runAction()
            #expect(LightShowFiles.data("t1") == t1 && !otherUndone)
        }
    }

    // D137
    @Test func anEmptyNewRigDoesNotTakeTheLights() async throws {
        try await with(side: "rig") { app, h, m in
            let rig = LightRigModel.shared
            rig.load(); await rig.settle()
            func fresh(_ s: String) -> String { "\(s) \(UUID().uuidString.prefix(6))" }
            let first = fresh("Bug club")
            #expect(rig.create(first, copy: false))
            let par = try #require(rig.profiles.first { $0.id == "generic-rgbw-par" })
            rig.add(par, mode: nil, count: 3); await rig.settle(); step(app, h)
            m.runSnapshotScript("on")
            #expect(m.isOn && m.venue?.name == first, "\(m.lastError ?? "")")
            let second = fresh("Next club")
            #expect(rig.create(second, copy: false)); step(app, h)
            #expect(m.venue?.name == first && m.venue?.fixtures.count == 3, "the running lights went to an empty rig")
            #expect(m.rigWaiting == first)
            if let shots = ProcessInfo.processInfo.environment["SUMMIT_LIGHTFIT_SHOTS"] {
                for _ in 0..<10 { h.pump(0.04); try? await Task.sleep(for: .milliseconds(10)) }
                h.png(URL(fileURLWithPath: shots).appendingPathComponent("lighting-rig-waiting.png"))
            }
            rig.add(par, mode: nil, count: 2); await rig.settle(); step(app, h)
            #expect(m.venue?.name == second && m.venue?.fixtures.count == 2 && m.rigWaiting == nil)
        }
    }

    // L34
    @Test func aRigFieldKeepsWhatWasTypedForTheLight() async throws {
        try await with(side: "rig") { app, h, m in
            let rig = LightRigModel.shared
            rig.load(); await rig.settle()
            #expect(rig.create("Field club \(UUID().uuidString.prefix(6))", copy: false))
            rig.add(try #require(rig.profiles.first { $0.id == "generic-rgbw-par" }), mode: nil, count: 2)
            await rig.settle(); step(app, h)
            let ids = try #require(rig.doc?.fixtures.map(\.id))
            rig.selected = ids[0]
            for _ in 0..<10 { h.pump(0.04); try? await Task.sleep(for: .milliseconds(10)) }
            let old = rig.fixture(ids[0])!.name, otherName = rig.fixture(ids[1])!.name
            let field = try #require(LightFit.find(NSTextField.self, in: h.window.contentView!).first { $0.isEditable && $0.stringValue == old }, "no name field")
            h.window.makeFirstResponder(field)
            let ed = try #require(field.currentEditor() as? NSTextView, "the field isn't being edited")
            ed.selectAll(nil); ed.insertText("Left par", replacementRange: ed.selectedRange())
            h.pump(0.1)
            rig.selected = ids[1]   // another light clicked on the plan
            for _ in 0..<10 { h.pump(0.04); try? await Task.sleep(for: .milliseconds(10)) }
            await rig.settle()
            #expect(rig.fixture(ids[0])?.name == "Left par", "the typed name was lost: \(rig.fixture(ids[0])?.name ?? "-")")
            #expect(rig.fixture(ids[1])?.name == otherName, "the name went to the other light")
        }
    }
}
}
