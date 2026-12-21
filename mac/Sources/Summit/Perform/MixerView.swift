import PerformEngine
import SummitUI
import SwiftUI

/// Centre column: per-deck EQ / filter / volume, meters, crossfader, master / phones / cue mix / Blend–Split.
struct PerformMixerPanel: View, Equatable {
    /// [perfui] See PerformDeckPanel: only its inputs (state and observation update it on their own).
    nonisolated static func == (a: Self, b: Self) -> Bool { a.model === b.model && a.compact == b.compact && a.pair == b.pair }
    let model: PerformModel
    let compact: Bool
    /// [decks] 0: channels A/B with the master section; 1: channels C/D (4-deck layout, under it).
    var pair = 0

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let _ = { if PerfDebug.on { Self._printChanges() } }()
        let (l, r) = (2 * pair, 2 * pair + 1)
        VStack(spacing: compact ? 4 : 8) {
            HStack(alignment: .top, spacing: compact ? 3 : 6) {
                knobs(l)
                fader(l)
                if pair == 0 { meters } else { Spacer().frame(width: 40) }
                fader(r)
                knobs(r)
            }
            .uiAnchor("perfmix.top.\(pair)")
            if pair == 0 {
                crossfader
                if model.deckCount < 4 {
                    outputRow
                    FidelityMasterLine(compact: compact)   // [fidelity] master true peak / LUFS-S, click for why
                }
            }
            if pair == 1 {   // [fixperf] 4 decks: master / phones / cue mix under C/D, so neither row is clipped
                outputRow
                FidelityMasterLine(compact: true)   // [fidelity] 4 decks: under C/D, where there is room
            }
        }
        .padding(.horizontal, compact ? 4 : Tokens.s2)
        .padding(.vertical, compact ? 4 : Tokens.s2)
        .opacity(model.audioOn ? 1 : 0.45)
        .uiAnchor("perfmix.panel.\(pair)")
    }

    private var size: CGFloat { compact ? 22 : 30 }

    private func knobs(_ d: Int) -> some View {
        let off = PerfS.filterOff
        return Grid(horizontalSpacing: 2, verticalSpacing: compact ? 0 : 2) {
            GridRow {
                PerformKnob(label: PerfS.hi, get: { model.decks.knobs(d).peek(.eqHigh) }, set: { model.setEQ(d, .high, $0) }, defaultValue: 0.5,
                     size: size, color: performDeckColor(d), help: PerfS.eqHelp(.high, d), format: PerfS.eqDB)
                    .uiAnchor("perf.hi.\(d)")
                PerformKnob(label: PerfS.mid, get: { model.decks.knobs(d).peek(.eqMid) }, set: { model.setEQ(d, .mid, $0) }, defaultValue: 0.5,
                     size: size, color: performDeckColor(d), help: PerfS.eqHelp(.mid, d), format: PerfS.eqDB)
            }
            GridRow {
                PerformKnob(label: PerfS.low, get: { model.decks.knobs(d).peek(.eqLow) }, set: { model.setEQ(d, .low, $0) }, defaultValue: 0.5,
                     size: size, color: performDeckColor(d), help: PerfS.eqHelp(.low, d), format: PerfS.eqDB)
                PerformKnob(label: PerfS.filter, get: { model.decks.knobs(d).peek(.filter) }, set: { model.setFilter(d, $0) }, defaultValue: 0.5,
                     size: size, color: Tokens.violet, help: PerfS.filterHelp(d), format: { PerfS.filterText($0, off: off) })
            }
        }
    }

    private func fader(_ d: Int) -> some View {
        VStack(spacing: 3) {
            Text(performDeckLetter(d)).font(Typo.display(10)).foregroundStyle(performDeckColor(d))
            PerformLiveFader(get: { model.decks.knobs(d).peek(.volume) }, set: { model.setVolume(d, $0) }, defaultValue: 0.8,
                             length: compact ? 70 : 112, color: performDeckColor(d), help: PerfS.volumeHelp(d))   // [livelayer]
            PerformLiveReadout(model: model, size: 9, sample: "100", align: .center) { m in   // [livelayer]
                ("\(Int((m.decks.knobs(d).peek(.volume) * 100).rounded()))", NSTokens.muted)
            }
        }
    }

    private var meters: some View {
        VStack(spacing: 3) {
            HStack(spacing: 0) {
                PerformLevelMeter(model: model).frame(width: 9).frame(width: 20)
                    .help(PerfS.masterMeterHelp)
                PerformLevelMeter(model: model, cue: true).frame(width: 9).frame(width: 20)
                    .help(PerfS.cueMeterHelp)
            }
            .frame(height: compact ? 80 : 128)
            HStack(spacing: 0) {
                Text(PerfS.mixShort).font(Typo.label(7.5)).foregroundStyle(Tokens.faint).fixedSize().frame(width: 20)
                    .help(PerfS.masterMeterHelp)
                Text(PerfS.cueShort).font(Typo.label(7.5)).foregroundStyle(Tokens.faint).fixedSize().frame(width: 20)
                    .help(PerfS.cueMeterHelp)
            }
        }
        .padding(.top, 2)
    }

    private var crossfader: some View {
        HStack(spacing: 6) {
            Text("A").font(Typo.display(9)).foregroundStyle(performDeckColor(0))
            PerformLiveFader(get: { model.mixerNow.crossfader }, set: { model.setCrossfader($0) }, defaultValue: 0.5,
                             vertical: false, length: compact ? 130 : 190, color: Tokens.tube, help: PerfS.crossfaderHelp)   // [livelayer]
            Text("B").font(Typo.display(9)).foregroundStyle(performDeckColor(1))
        }
        .overlay(alignment: .top) {
            PerformLiveReadout(model: model, size: 8.5, sample: "A 100%", align: .center) { m in (PerfS.crossfaderText(m.mixerNow.crossfader), NSTokens.faint) }   // [livelayer]
                .offset(y: -9)
        }
    }

    private var outputRow: some View {
        HStack(alignment: .top, spacing: 4) {
            PerformKnob(label: PerfS.master, get: { model.mixerNow.master }, set: { model.setMaster($0) }, defaultValue: 0.8,
                        size: compact ? 20 : 24, color: Tokens.tube, help: PerfS.masterHelp, format: { "\(Int(($0 * 100).rounded()))" })   // [livelayer]
            PerformKnob(label: PerfS.phones, get: { model.mixerNow.phones }, set: { model.setPhones($0) }, defaultValue: 0.8,
                        size: compact ? 20 : 24, color: Tokens.cyan, help: PerfS.phonesHelp, format: { "\(Int(($0 * 100).rounded()))" })
            PerformKnob(label: PerfS.cueMix, get: { model.mixerNow.cueMix }, set: { model.setCueMix($0) }, defaultValue: 0.5,
                        size: compact ? 20 : 24, color: Tokens.cyan, help: PerfS.cueMixHelp, format: PerfS.cueMixText)
            VStack(spacing: 3) {
                Text(PerfS.phonesMode).labelStyle(9, tracking: 1)
                Segmented(selection: Binding(get: { model.mixer.mode }, set: { model.setHeadphoneMode($0) }),
                          options: [(HeadphoneMode.blend, PerfS.blend), (.split, PerfS.split)], compact: true)
                    .fixedSize()   // [fixperf] never wraps to "BLEN / D" in the 4-deck column
                    .help(PerfS.modeHelp)
            }
        }
        .padding(.bottom, -2.5)   // [livelayer] the live knobs' readout boxes are taller than Knob's text (empty space under the digits; the next row is ≥ 4 pt away)
    }
}
