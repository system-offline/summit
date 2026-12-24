import AppKit
import PerformEngine
import SummitUI
import SwiftUI

// [ctlview] Settings per controller (by port name): connects by itself, the size of a turn of its jog wheels, and whether
// its own MASTER / PHONES knobs also turn Summit. The engine does the connecting (`units.set`, engine side: units.rs).

struct CtlUnitPrefs: Codable, Equatable, Sendable {
    var auto = true
    var jogTicks: Double?
    var leaveLevels = false
    /// The line that offers to set the jog wheels was answered or closed.
    var jogAsked: Bool?

    var params: [String: Any] {
        var p: [String: Any] = ["auto": auto, "leave_levels": leaveLevels]
        if let jogTicks { p["jog_ticks"] = jogTicks }
        return p
    }
}

@MainActor @Observable
final class CtlUnits {
    static let shared = CtlUnits()
    nonisolated static let key = "perform.units"
    nonisolated static let quiet: Bool = {
        let env = ProcessInfo.processInfo.environment
        return env["SUMMIT_PERFORM_OUTPUT"] == "null" || env["SUMMIT_UIQA"] != nil || CommandLine.arguments.contains { $0.hasPrefix("--snapshot") }
    }()
    private(set) var prefs: [String: CtlUnitPrefs] = CtlUnits.read()

    nonisolated static func read() -> [String: CtlUnitPrefs] {
        guard let d: Data = FastPrefs.read(key) else { return [:] }
        return (try? JSONDecoder().decode([String: CtlUnitPrefs].self, from: d)) ?? [:]
    }
    func of(_ port: String) -> CtlUnitPrefs { prefs[port] ?? CtlUnitPrefs() }
    func change(_ port: String, _ f: (inout CtlUnitPrefs) -> Void) {
        var p = of(port)
        f(&p)
        guard p != of(port) else { return }
        prefs[port] = p
        if let d = try? JSONEncoder().encode(prefs) { FastPrefs.store.set(d, forKey: Self.key) }
        if let e = PerformModel.shared.engine { Self.push(e, prefs, dir: CtlModel.dir) }
    }
    /// Tests: forget everything.
    func reload() { prefs = Self.read() }

    /// Tell the engine; from the first call on, known controllers connect when they are plugged in.
    /// (Tests and snapshots never do: they would take a controller that is plugged in.)
    nonisolated static func push(_ e: Engine, _ prefs: [String: CtlUnitPrefs], dir: URL) {
        guard !quiet else { return }
        _ = try? ControllerAPI.call(e, "units.set", ["dir": dir.path, "prefs": prefs.mapValues(\.params)], as: Bool.self)
    }

    /// The DDJ-FLX10's jog size isn't documented: its first connection offers to set it.
    static func wantsJog(_ port: String) -> Bool { port.uppercased().contains("FLX10") }
    /// Units whose MASTER / PHONES knobs rekordbox leaves to the unit (nobody has confirmed it on one yet).
    static func hasOwnLevels(_ port: String) -> Bool { port.uppercased().contains("FLX4") }
}

/// Where a fader or knob of the controller stands while it waits to take over (engine: `CtlEvent::Pickup`), 0...1 of its
/// travel. Read by the widgets every frame; empty almost always.
@MainActor final class CtlPickups {
    static let shared = CtlPickups()
    private var at: [String: Double] = [:]
    func set(_ control: String, _ deck: Int, _ hardware: Double?) { at["\(control)/\(deck)"] = hardware }
    func clear() { at.removeAll() }
    func hardware(_ control: String, _ deck: Int = 0) -> Double? { at.isEmpty ? nil : at["\(control)/\(deck)"] }
    static var color: NSColor { PKColor.sign }
}

@MainActor enum CtlUnitS {
    static var auto: String { L("ctl.unit.auto", en: "Connects by itself") }
    static var autoHelp: String { L("ctl.unit.auto.h", en: "On: this controller connects as soon as it is plugged in. Nothing that plays changes when it does. Off: it is disconnected and waits for Connect.") }
    static var jog: String { L("ctl.unit.jog", en: "Set jog wheels…") }
    static var jogHelp: String { L("ctl.unit.jog.h", en: "One turn of the wheel tells Summit its size, so a scratch moves the track as far as your hand") }
    static var levels: String { L("ctl.unit.levels", en: "Its level knobs turn Summit") }
    static var levelsHelp: String { L("ctl.unit.levels.h", en: "MASTER and PHONES on the controller also turn Summit. Turn this off if the knobs turn the sound down twice: then only the controller's own volume follows them") }
    static func offer(_ p: String) -> String { L("ctl.unit.offer", en: "{p} is connected. Set its jog wheels with one turn, so scratches match your hand.", ["p": p]) }
    static var setNow: String { L("ctl.unit.setnow", en: "Set jog wheels") }
    static var close: String { L("ctl.unit.close", en: "Close. You can set them later in Controllers.") }
    static var turnTitle: String { L("ctl.unit.turn", en: "Turn the top of one jog wheel once round, clockwise, then press Done") }
    static var turnNote: String { L("ctl.unit.turn.n", en: "The wheels don't move the music while this is open.") }
    static func counted(_ n: Int) -> String { n == 0 ? L("ctl.unit.counted0", en: "Waiting for the wheel") : L("ctl.unit.counted", en: "{n} steps", ["n": "\(n)"]) }
    static var done: String { L("ctl.unit.done", en: "Done") }
    static var again: String { L("ctl.unit.again", en: "Start over") }
    static var standard: String { L("ctl.unit.standard", en: "Back to standard") }
    static var tooFew: String { L("ctl.unit.toofew", en: "That was less than a turn. Try once more.") }
}

/// The one-turn setting: counts the wheel's steps while it is open.
struct JogTurnView: View {
    let port: String
    @State private var ticks = 0
    @State private var short = false
    @State private var unit = 0
    let close: () -> Void
    private let timer = Timer.publish(every: 0.15, on: .main, in: .common).autoconnect()

    @discardableResult private func measure(_ on: Bool) -> Double? {
        guard let e = PerformModel.shared.engine else { return nil }
        return (try? ControllerAPI.call(e, "jog.measure", ["on": on, "unit": CtlModel.unit(at: port)], as: Double?.self)) ?? nil
    }
    /// Opens it from a button; Done closes it, so do Esc and a click outside.
    static func open(_ port: String, state: PKScreenState, from v: NSView, below: Bool) {
        weak var p: NSPopover?
        p = PKPopover.show(JogTurnView(port: port, close: { p?.close() }), state: state, from: v, below: below, width: 320)
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(CtlUnitS.turnTitle).font(Typo.body(12.5)).foregroundStyle(Tokens.hi).fixedSize(horizontal: false, vertical: true)
            Text(short ? CtlUnitS.tooFew : CtlUnitS.counted(ticks)).font(Typo.mono(12)).foregroundStyle(short ? Tokens.sign : Tokens.text)
            Text(CtlUnitS.turnNote).font(Typo.body(11)).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                FlatButton(CtlUnitS.done, kind: .primary) { finish() }
                FlatButton(CtlUnitS.again, kind: .outline) { measure(true); ticks = 0; short = false }
                Spacer(minLength: 0)
                if CtlUnits.shared.of(port).jogTicks != nil {
                    FlatButton(CtlUnitS.standard, kind: .ghost) {
                        CtlUnits.shared.change(port) { $0.jogTicks = nil; $0.jogAsked = true }
                        close()
                    }
                }
            }
        }
        .padding(14)
        .onAppear { unit = CtlModel.unit(at: port); measure(true) }
        .onDisappear { measure(false) }
        .onReceive(timer) { _ in
            guard let e = PerformModel.shared.engine else { return }
            let n = Int(((try? ControllerAPI.call(e, "jog.ticks", ["unit": unit], as: Double?.self)) ?? nil) ?? 0)
            if n != ticks { ticks = n; short = false }
        }
    }
    private func finish() {
        guard let n = measure(false), n >= 100, n <= 40000 else { short = true; ticks = 0; measure(true); return }
        CtlUnits.shared.change(port) { $0.jogTicks = n.rounded(); $0.jogAsked = true }
        close()
    }
}
