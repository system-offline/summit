import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Deck label colour and number (`1`–`4`, rekordbox convention) and hot-cue pad letter (`A`–`H`).
func performDeckColor(_ d: Int) -> Color { Color(hex: PerformColors.deck[max(d, 0) % PerformColors.deck.count]) }
func performDeckLetter(_ d: Int) -> String { String(max(d, 0) + 1) }
func performPadLetter(_ i: Int) -> String { String(UnicodeScalar(UInt8(65 + min(max(i, 0), 7)))) }

// PerformDeckButton, PerformHotCuePad, PerformCueKey, PerformRangePicker: DeckControls/ (Rail style).

/// PerformShake when `trigger` changes (a refused action).
struct PerformShake: GeometryEffect {
    var amount: CGFloat = 6
    var animatableData: CGFloat
    func effectValue(size: CGSize) -> ProjectionTransform {
        ProjectionTransform(CGAffineTransform(translationX: amount * sin(animatableData * .pi * 4), y: 0))
    }
}

/// Shared reason string for a disabled MASTER button, driven strictly by Core's `MasterEligibility`.
@MainActor func performMasterReason(_ eligibility: MasterEligibility) -> String? {
    switch eligibility {
    case .allowed: return nil
    case .noTrack: return PerfS.loadFirst
    case .noBpm: return PerfS.syncNoBPM
    case .anotherDeckPlaying(let leader): return PerfS.masterStands(leader)
    }
}

/// [akdecks] The feature row (slip · Q · master · grid · memory cues) in SwiftUI, for the 4-deck ⋯ popover; the deck
/// panels draw it in AppKit (PKDeckView).
struct PerformFeatureRow: View {
    let d: Int
    let model: PerformModel
    let emptyReason: String?
    var short = false

    private var deck: PerformDeckUI { model.decks[d] }
    private func refuse(_ why: String) { model.refuse(d, why) }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 4) {
            PerformDeckGroup {
            PerformDeckButton(title: PerfS.slipTitle, lit: deck.slip, role: .toggle, color: Tokens.violet, reason: emptyReason,
                              help: PerfS.slipHelp, height: 22, onRefuse: refuse) { model.setSlip(d, !deck.slip) }
            PerformDeckButton(title: PerfS.quantizeTitle, lit: deck.quantize, role: .toggle, color: Tokens.tube, reason: model.audioOn ? nil : PerfS.audioOffHint,
                              help: PerfS.quantizeHelp, height: 22, onRefuse: refuse) { model.setQuantize(d, !deck.quantize) }
            PerformDeckButton(title: short ? "" : PerfS.masterTitle, icon: short ? "crown" : nil, lit: deck.master, role: .toggle, color: Tokens.green,
                              reason: emptyReason ?? performMasterReason(deck.masterEligibility),
                              help: PerfS.masterDeckHelp, height: 22, onRefuse: refuse) { model.makeMaster(d) }
            }
            PerformGridToggle(model: model, d: d, height: 22, short: short, onRefuse: refuse)   // [sync] Static / Dynamic grid
            Spacer(minLength: 4)
            PerformDeckGroup {
            PerformDeckButton(icon: "chevron.left", lit: false, reason: emptyReason ?? (deck.memoryCues.isEmpty ? PerfS.memoryHelp : nil),
                              help: PerfS.memoryHelp, width: 24, height: 22, onRefuse: refuse) { model.callCue(d, -1) }
            PerformDeckButton(title: PerfS.memoryTitle, lit: false, color: Color(hex: PerformColors.cue), reason: emptyReason,
                              help: PerfS.memoryHelp, height: 22, onRefuse: refuse) { model.memoryCue(d) }
                .contextMenu {
                    ForEach(deck.memoryCues, id: \.self) { t in
                        Button(PerfS.deleteMemory(PerformTimeText.precise(t))) { model.deleteMemoryCue(d, at: t) }
                    }
                }
            PerformDeckButton(icon: "chevron.right", lit: false, reason: emptyReason ?? (deck.memoryCues.isEmpty ? PerfS.memoryHelp : nil),
                              help: PerfS.memoryHelp, width: 24, height: 22, onRefuse: refuse) { model.callCue(d, 1) }
            }
            if !short && !deck.memoryCues.isEmpty {
                Text(PerfS.memoryCount(deck.memoryCues.count)).font(Typo.mono(9)).foregroundStyle(Tokens.faint).fixedSize()
            }
        }
    }
}

// [sync] Static / Dynamic grid toggle (Perform decks and Lighting's compact decks). Lit = dynamic;
// violet while the playhead is in a low-confidence span of the dynamic grid.
struct PerformGridToggle: View {
    let model: PerformModel
    let d: Int
    var height: CGFloat = 26
    /// Narrow decks: an icon (a steady line = static, a wavy line = dynamic) instead of the word.
    var short = false
    var onRefuse: (String) -> Void = { _ in }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let deck = model.decks[d]
        let dynamic = deck.gridDynamic && deck.hasDynamicGrid
        let reason: String? = !deck.loaded ? nil : (deck.hasDynamicGrid || deck.gridDynamic ? nil : PerfS.gridNoDynamic)
        // [beatlab] One tempo doesn't hold for this track: STATIC is dimmed (still clickable) and says why.
        let poor: Double? = deck.loaded && d < model.poorStaticFit.count ? model.poorStaticFit[d] : nil
        PerformDeckButton(title: short ? "" : (dynamic ? PerfS.gridDynamic : PerfS.gridStatic),
                          icon: short ? (dynamic ? "waveform.path" : "minus") : nil, lit: dynamic,
                          color: dynamic && deck.gridUnsure ? Tokens.violet : Tokens.cyan,
                          reason: deck.loaded ? reason : L("light.deck.loadFirst", en: "Load a track first"),
                          help: (poor.map { PerfS.gridStaticPoor($0, showing: !dynamic) + "\n" } ?? "") + PerfS.gridHelp
                              + (dynamic && deck.gridUnsure ? "\n" + PerfS.gridUnsureHelp : ""),
                          height: height, onRefuse: onRefuse, dimmed: poor != nil && !dynamic) {
            model.setSyncGrid(d, dynamic: !deck.gridDynamic)
        }
        .uiAnchor("perf.grid.\(d)")
    }
}
