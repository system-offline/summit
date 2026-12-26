import AppKit
import IOKit.ps
import PerformEngine
import SummitUI

// [swshell] Live mode's look-out. Turning Live mode on runs the pre-gig check once; while it is on, a lost power cable or
// controller says so in the usual quiet message line, with a button that opens the check. Never a window by itself.
// Off = nothing runs. On: macOS tells about power; the controller's change counter is read every 2 s (no engine call
// while it stands still).

/// What is compared from one reading to the next (pure).
struct GigWatchState: Equatable, Sendable { var battery = false; var controller: String? }

enum GigWatchEvent: Equatable { case powerLost, powerBack, controllerLost(String), controllerBack(String) }

enum GigWatchRules {
    /// `gone`: readings in a row without the controller that was there (one alone is a blip).
    static func events(_ a: GigWatchState, _ b: GigWatchState) -> [GigWatchEvent] {
        var e: [GigWatchEvent] = []
        if a.battery != b.battery { e.append(b.battery ? .powerLost : .powerBack) }
        if let c = a.controller, b.controller == nil { e.append(.controllerLost(c)) }
        if a.controller == nil, let c = b.controller { e.append(.controllerBack(c)) }
        return e
    }
    @MainActor static func text(_ e: GigWatchEvent) -> String {
        switch e {
        case .powerLost: L("gw.powerLost", en: "The Mac is running on battery. Check the power cable.")
        case .powerBack: L("gw.powerBack", en: "Power is back.")
        case .controllerLost(let c): L("gw.ctlLost", en: "{c} is disconnected. Check its USB cable.", ["c": c])
        case .controllerBack(let c): L("gw.ctlBack", en: "{c} is connected again.", ["c": c])
        }
    }
    /// The line when Live mode goes on; nil: all fine (Live mode's own message says enough).
    @MainActor static func summary(_ items: [GigItem]) -> String? {
        let bad = items.filter { ($0.state == .fail || $0.state == .warn) && $0.id != "live" }
        guard !bad.isEmpty else { return nil }
        return L("gw.summary", en: "Live mode is on. Worth a look: {x}", ["x": bad.map { $0.title.lowercased() }.joined(separator: ", ")])
    }
}

@MainActor final class GigWatch {
    static let shared = GigWatch()
    weak var app: AppModel?
    private var state = GigWatchState()
    private var missed = 0
    private var timer: Timer?
    private var power: CFRunLoopSource?
    private var gen: UInt64?
    private var start: Task<Void, Never>?
    /// How many engine reads the look-out made (tests: none while nothing changes).
    private(set) var engineReads = 0
    var isRunning: Bool { timer != nil }

    func liveChanged(_ on: Bool) { on ? begin() : end() }

    private func begin() {
        end()
        state = GigWatchState(battery: Self.onBattery(), controller: nil)
        gen = nil; missed = 0; seen = false
        let t = Timer(timeInterval: 2, repeats: true) { _ in MainActor.assumeIsolated { GigWatch.shared.tick() } }
        t.tolerance = 0.5
        RunLoop.main.add(t, forMode: .common)
        timer = t
        if let s = IOPSNotificationCreateRunLoopSource({ _ in MainActor.assumeIsolated { GigWatch.shared.powerChanged() } }, nil)?.takeRetainedValue() {
            CFRunLoopAddSource(CFRunLoopGetMain(), s, .defaultMode)
            power = s
        }
        start = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1.5))   // Live mode's own message first
            guard let self, !Task.isCancelled, let app = self.app else { return }
            let m = GigCheckModel(app)
            await m.read()
            guard !Task.isCancelled, let t = GigWatchRules.summary(m.items) else { return }
            self.say(t)
        }
    }

    private func end() {
        start?.cancel(); start = nil
        timer?.invalidate(); timer = nil
        if let power { CFRunLoopRemoveSource(CFRunLoopGetMain(), power, .defaultMode) }
        power = nil
    }

    private func powerChanged() { var n = state; n.battery = Self.onBattery(); apply(n) }

    private func tick() {
        guard let e = PerformModel.shared.engine else { return }
        let g = e.controllerGen
        guard g != gen || missed > 0 else { return }
        gen = g
        engineReads += 1
        Task.detached(priority: .utility) {
            let st = try? ControllerAPI.call(e, "state", as: ControllerEngineState.self)
            let name = st.flatMap { $0.connected ? $0.port ?? $0.map.name : nil }
            await GigWatch.shared.controllerRead(name)
        }
    }

    func controllerRead(_ name: String?) {
        if name == nil, state.controller != nil, missed == 0 { missed = 1; return }   // a blip: look again first
        let first = state.controller == nil && !seen
        missed = 0
        if name != nil { seen = true }
        var n = state; n.controller = name
        if first { state = n } else { apply(n) }
    }
    private var seen = false

    private func apply(_ n: GigWatchState) {
        let e = GigWatchRules.events(state, n)
        state = n
        guard timer != nil, let last = e.last else { return }
        say(GigWatchRules.text(last), button: last != .powerBack && !{ if case .controllerBack = last { true } else { false } }())
    }

    private func say(_ t: String, button: Bool = true) {
        guard let app else { return }
        if button { app.toasts.show(t, action: L("gw.show", en: "Show Check"), seconds: 12, topic: "gig") { GigCheckPanel.shared.open(app) } } else { app.toasts.show(t, topic: "gig") }
    }

    static func onBattery() -> Bool {
        guard let blob = IOPSCopyPowerSourcesInfo()?.takeRetainedValue() else { return false }
        return (IOPSGetProvidingPowerSourceType(blob)?.takeUnretainedValue() as String?) == kIOPSBatteryPowerValue
    }
}
