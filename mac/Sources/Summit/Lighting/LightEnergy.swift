// [energy] The lighting level: Off / Low / High, one control for the whole mix (perform/LIGHTING_ENERGY.md).
// Off = lighting off (nothing runs). Low and High are the two variants every generated show has; the level
// applies to every deck and whatever is playing, and a change crossfades over two beats.
import PerformEngine
import SummitUI
import SwiftUI

@MainActor @Observable
final class LightEnergy {
    static let shared = LightEnergy()

    enum Level: String { case off, low, high }

    /// The level lighting plays at while on (remembered across launches; lighting itself starts off, as always).
    private(set) var on: Lighting.Energy = Lighting.Energy(rawValue: UserDefaults.standard.string(forKey: "light.energy") ?? "") ?? .high

    var level: Level {
        let m = LightModel.shared
        return m.isOn || m.starting ? (on == .low ? .low : .high) : .off
    }

    func set(_ l: Level) {
        let m = LightModel.shared
        switch l {
        case .off: m.turnOff()
        case .low, .high:
            on = l == .low ? .low : .high
            if !LightModel.isSnapshot { UserDefaults.standard.set(on.rawValue, forKey: "light.energy") }
            if m.isOn { try? m.liveLighting?.setEnergy(on) } else { m.turnOn() }   // turnOn applies `on`
        }
    }

    /// Lighting was just enabled: play the remembered level.
    func apply(to l: Lighting) { try? l.setEnergy(on) }

    /// "Low · the same show turned down" etc., for the line beside the control.
    var statusText: String {
        switch level {
        case .off: return L("light.off", en: "Off · costs nothing")
        case .low: return L("light.energy.low.status", en: "Low · the same shows, turned down")
        case .high: return L("light.energy.high.status", en: "High · the full show")
        }
    }
}

/// Off / Low / High. Replaces the Lighting on/off switch in the control bar.
struct LightEnergyControl: View {
    private var e: LightEnergy { LightEnergy.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: Tokens.s2) {
            Text(L("nav.lighting", en: "Lighting")).labelStyle(11, color: e.level == .off ? Tokens.muted : Tokens.hi).fixedSize()
            Segmented(selection: Binding(get: { e.level }, set: { e.set($0) }),
                      options: [(LightEnergy.Level.off, L("light.energy.off", en: "Off")),
                                (LightEnergy.Level.low, L("light.energy.low", en: "Low")),
                                (LightEnergy.Level.high, L("light.energy.high", en: "High"))],
                      compact: true)
                .fixedSize()
        }
        .help(L("light.energy.help",
                en: "The lighting level for the whole mix. Off: nothing runs (no thread, no output). Low: every show's low-energy version (same colours and structure; lower levels, no strobe or white hits, slower moves) for earlier in the night. High: the full show. Low and High start Perform's engine; switching between them crossfades over two beats."))
    }
}
