import SummitUI
import SwiftUI

/// [waveread] Settings › Waveforms: how Perform's waveforms are drawn (`PerformWaveLook`). A section of its own.
struct WaveDisplaySection: View {
    @State private var dim = PerformWaveLook.dimIdle
    @State private var colours = PerformWaveLook.colours

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            SyncHead(L("wavelook.title", en: "Waveforms"))
            Toggle(L("wavelook.dim", en: "Dim decks that aren't playing"), isOn: $dim)
                .toggleStyle(.switch).controlSize(.small).font(Typo.body(12.5))
                .help(L("wavelook.dimHelp", en: "In Perform, a deck that is paused or has its channel fader down is drawn at half brightness while another deck plays. Cues and the playhead stay bright."))
                .uiAnchor("settings.waveforms.dim")
                .onChange(of: dim) { _, v in PerformWaveLook.dimIdle = v }
            HStack(spacing: 12) {
                Text(L("wavelook.colours", en: "Waveform colors")).font(Typo.body(12.5))
                Segmented(selection: $colours, options: [(.blended, L("wavelook.blended", en: "Blended")), (.bands, L("wavelook.bands", en: "3-band")), (.blue, L("wavelook.blue", en: "Blue"))], compact: true)
                    .uiAnchor("settings.waveforms.colours")
                    .onChange(of: colours) { _, v in PerformWaveLook.colours = v }
            }
            Text(L("wavelook.coloursHelp2", en: "Blended: one shape whose color shows what is sounding: bass red-orange, mids green, highs blue, and mixes of them. 3-band: three layers, bass blue, mids amber, highs white. Blue: the earlier look, three shades of blue."))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
        }
        .onAppear { dim = PerformWaveLook.dimIdle; colours = PerformWaveLook.colours }
    }
}
