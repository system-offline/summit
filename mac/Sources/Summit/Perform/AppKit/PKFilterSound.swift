import SummitUI
import SwiftUI

/// [r37] Resonance, width and drive of the filter knobs: opened from the FILTER label in the mixer.
struct PKFilterSound: View {
    private let m = AudioOutputModel.shared

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(PerfS.filterSound).labelStyle(10, tracking: 1.2)
                Spacer()
                FlatButton(PerfS.filterReset, kind: .ghost, compact: true) { m.filterShape = .init() }
                    .disabled(m.filterShape == .init())
            }
            HStack(alignment: .top, spacing: 26) {
                knob(PerfS.resonance, PerfS.resonanceHelp, \.resonance, "filterSound.resonance")
                knob(PerfS.width, PerfS.widthHelp, \.width, "filterSound.width")
                knob(PerfS.drive, PerfS.driveHelp, \.drive, "filterSound.drive")
            }
            .frame(maxWidth: .infinity)
            Text(PerfS.filterSoundHelp).font(Typo.small).foregroundStyle(Tokens.muted)
        }
        .padding(14)
    }

    private func knob(_ name: String, _ help: String, _ k: WritableKeyPath<AudioOutputModel.FilterShape, Double>, _ anchor: String) -> some View {
        PerformKnob(label: name, get: { m.filterShape[keyPath: k] }, set: { m.filterShape[keyPath: k] = $0 },
                    defaultValue: AudioOutputModel.FilterShape()[keyPath: k], size: 40, color: Tokens.violet, help: help,
                    format: { "\(Int(($0 * 100).rounded()))%" })
            .uiAnchor(anchor)
    }
}
