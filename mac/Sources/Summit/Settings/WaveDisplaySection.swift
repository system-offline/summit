import SummitUI
import SwiftUI

/// [waveread] Settings › Waveforms: how Perform's waveforms are drawn (`PerformWaveLook`). A section of its own.
struct WaveDisplaySection: View {
    @State private var dim = PerformWaveLook.dimIdle
    @State private var blue = PerformWaveLook.blue

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            SyncHead(L("wavelook.title", en: "Waveforms"))
            Toggle(L("wavelook.dim", en: "Dim decks that aren't playing"), isOn: $dim)
                .toggleStyle(.checkbox).font(Typo.body(12.5))
                .help(L("wavelook.dimHelp", en: "In Perform, a deck that is paused or has its channel fader down is drawn at half brightness while another deck plays. Cues and the playhead stay bright."))
                .uiAnchor("settings.waveforms.dim")
                .onChange(of: dim) { _, v in PerformWaveLook.dimIdle = v }
            HStack(spacing: 12) {
                Text(L("wavelook.colours", en: "Waveform colours")).font(Typo.body(12.5))
                Segmented(selection: $blue, options: [(false, L("wavelook.bands", en: "3-band")), (true, L("wavelook.blue", en: "Blue"))], compact: true)
                    .uiAnchor("settings.waveforms.colours")
                    .onChange(of: blue) { _, v in PerformWaveLook.blue = v }
            }
            Text(L("wavelook.coloursHelp", en: "3-band: bass is blue, mids are amber, highs are white. Blue: the earlier look, three shades of blue."))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
        }
        .onAppear { dim = PerformWaveLook.dimIdle; blue = PerformWaveLook.blue }
    }
}
