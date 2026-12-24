import AppKit
import PerformEngine
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [units] Several controllers on the Controllers screen, through real clicks: pick one, learn on it, switch it off,
/// remove it. The controllers are simulated (no MIDI port is opened). `UNITS_SHOTS=<dir>`: pictures at every size.
extension UIQA {
@MainActor @Suite(.serialized) struct TwoControllersTests {
    typealias Hand = FXStripTests.Hand

    static func midi(_ e: Engine, _ unit: Int, _ b: [Int]) throws {
        _ = try ControllerAPI.call(e, "unit.midi", ["unit": unit, "bytes": b], as: Bool.self)
    }

    @Test(arguments: [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945), CGSize(width: 1440, height: 869)])
    func eachControllerHasItsMapSwitchAndLearning(_ size: CGSize) async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            let saved = UserDefaults.standard.data(forKey: CtlModel.rememberedKey)
            defer { UserDefaults.standard.set(saved, forKey: CtlModel.rememberedKey) }
            UserDefaults.standard.set(0, forKey: "controllers.tab")
            let m = PerformModel.shared, c = CtlModel.shared
            m.startAudio()
            let e = try #require(m.engine)
            ShellScreens.registerDefaults()
            let app = AppModel(route: Route(.controllers), snapshot: true)
            let h = UIHost(size: size) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1); c.pollQueue.sync {}; h.pump(0.3)
            c.demoUnits(e)
            defer { for u in c.units where u.unit > 0 { c.forget(u.unit) } }
            h.pump(0.4)
            let hand = Hand(h: h)
            let root = try #require(h.window.contentView)
            @MainActor func rows() -> [CKPortRow] { PerformSetTests.find(root, CKPortRow.self).filter { !$0.isHiddenOrVeiled && $0.item?.unit != nil } }
            @MainActor func row(_ port: String) throws -> CKPortRow {
                let r = rows().first { $0.item?.port == port }
                return try #require(r, "no row for \(port)")
            }
            @MainActor func shot(_ n: String) {
                guard let dir = ProcessInfo.processInfo.environment["UNITS_SHOTS"] else { return }
                try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
                h.savePNG("\(dir)/\(n)-\(Int(size.width))x\(Int(size.height)).png")
            }
            @MainActor func button(_ r: CKPortRow, _ t: String) throws -> PKFlatButton {
                let b = PerformSetTests.find(r, PKFlatButton.self).first { $0.title == t && !$0.isHidden }
                return try #require(b, "no \(t)")
            }
            #expect(rows().count == 2)

            // Pick the box: its own map, on decks E and F.
            try hand.click(try row("MIDI Mix"), 0.3)
            let box = c.unit
            #expect(box > 0 && c.map?.id == c.units.first { $0.unit == box }?.map.id)
            #expect(c.map?.routing == [4, 5] && c.deckPair == 2)
            // Nothing on a row covers something else.
            for r in rows() {
                let v = r.subviews.filter { !$0.isHidden && $0.frame.width > 2 }
                for (i, a) in v.enumerated() { for b in v[(i + 1)...] { #expect(a.frame.intersection(b.frame).height <= 3, "\(r.item?.port ?? ""): \(a) over \(b)") } }
            }
            shot("box")

            // Learn on it, through a cell of the table; a message from the other controller doesn't count.
            let tables = PerformSetTests.find(root, CKFunctionsView.self)
            let table = try #require(tables.first)
            let fns = PerformSetTests.find(table, CKFnRowView.self).first { $0.row?.action.deck == true && !$0.isHiddenOrVeiled }
            let fn = try #require(fns)
            let action = try #require(fn.row?.action.id)
            let at = CGPoint(x: Tokens.s4 + 220 + 100, y: fn.bounds.midY)
            try hand.send(.leftMouseDown, fn, at); try hand.send(.leftMouseUp, fn, at); h.pump(0.2)
            #expect(c.learning?.action == action && c.learning?.deck == 4)
            let flx = try #require(c.units.first { $0.port == "DDJ-FLX4" }?.unit)
            try Self.midi(e, flx, [0x9F, 0x7A, 127, 0x9F, 0x7A, 0]); h.pump(0.2)
            #expect(c.learning != nil, "the other controller must not be learned")
            try Self.midi(e, box, [0x9F, 0x7B, 127, 0x9F, 0x7B, 0]); h.pump(0.2); c.poll()
            #expect(c.learning == nil)
            #expect(c.bindings(action, deck: 4).contains { $0.midi == "9F 7B" })
            #expect(c.saved.contains { $0.id == c.map?.id }, "a changed map is saved")
            #expect(c.map?.options?.centerZone == 0.02, "saving keeps the center zone")
            #expect(c.remembered(box)?.map == c.map?.id, "and comes back with that map")

            // The other one: its own map and monitor.
            try hand.click(try row("DDJ-FLX4"), 0.3)
            #expect(c.unit == flx && c.map?.inputs.contains { $0.midi == "9F 7B" } == false && c.deckPair == 0)
            shot("flx4")

            // Off and on again; pulled out: still listed.
            try hand.click(try button(row("MIDI Mix"), CtlS.turnOff), 0.3)
            #expect(c.units.first { $0.unit == box }?.on == false && c.unit == flx, "the switch doesn't pick the row")
            shot("off")
            try hand.click(try button(row("MIDI Mix"), CtlS.turnOn), 0.3)
            #expect(c.units.first { $0.unit == box }?.on == true)
            _ = try ControllerAPI.call(e, "unit.plug", ["unit": box, "on": false], as: Bool.self)
            h.pump(0.4)
            let gone = try row("MIDI Mix")
            #expect(gone.item?.present == false)
            shot("unplugged")

            // Removed.
            let xs = PerformSetTests.find(gone, PKIconButton.self).first { !$0.isHidden }
            let x = try #require(xs)
            try hand.click(x, 0.3)
            #expect(rows().map { $0.item?.port } == ["DDJ-FLX4"])
            #expect(c.remembered(box) == nil)
        }
        }
    }
}
}

extension CtlModel {
    @MainActor func remembered(_ unit: Int) -> Remembered? {
        guard let p = units.first(where: { $0.unit == unit })?.port else { return nil }
        return Self.remembered.first { $0.port == p }
    }
}
