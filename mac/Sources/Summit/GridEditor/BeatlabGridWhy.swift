import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// [beatlab] The grid editor's "why this grid" line: which tracker made the analysed grid (Summit Beat Tracker or
/// the basic tracker, and why it fell back), what kind of track it found, and how well one constant tempo fits.
struct BeatlabGridWhyStrip: View {
    let why: BeatGridWhy?
    /// The grid being edited is the analysed one (else the line is about the analysed grid kept next to it).
    let editingAnalysed: Bool

    var body: some View {
        let parts = BeatlabGridWhyText.parts(why)
        HStack(spacing: Tokens.s2) {
            Text(editingAnalysed ? BeatlabGridWhyText.headThis : BeatlabGridWhyText.headAnalysed).labelStyle(9.5, color: Tokens.faint, tracking: 1.2)
            ForEach(Array(parts.enumerated()), id: \.offset) { i, p in
                if i > 0 { Text("·").font(Typo.small).foregroundStyle(Tokens.faint) }
                Text(p.text).font(Typo.small).foregroundStyle(p.warn ? Color(red: 1, green: 0.77, blue: 0.42) : Tokens.muted).lineLimit(1)
                    .help(p.help)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 24)
        .uiAnchor("ge.why")
    }
}

@MainActor
enum BeatlabGridWhyText {
    struct Part: Equatable {
        var text: String
        var help: String
        var warn = false
    }

    static var headThis: String { L("ge.why.this", en: "THIS GRID") }
    static var headAnalysed: String { L("ge.why.analysed", en: "ANALYZED GRID") }

    static func parts(_ w: BeatGridWhy?) -> [Part] {
        guard let w, let path = w.path else {
            return [Part(text: L("ge.why.none", en: "Basic tracker (analyzed without the neural model)"),
                         help: L("ge.why.noneHelp", en: "This grid has no stored explanation: it was analyzed by the basic tracker, or before the Summit Beat Tracker existed. Settings › Library database › Beat grids shows which tracker runs now."))]
        }
        if path != "sbt" {
            let reason = w.fallback ?? "?"
            return [Part(text: L("ge.why.fallback", en: "Basic tracker — the Summit Beat Tracker gave no usable grid: {r}", ["r": reason]),
                         help: L("ge.why.fallbackHelp", en: "The neural tracker failed or found too little on this track, so the basic tracker's grid was stored instead. Check it by ear with Click."),
                         warn: true)]
        }
        var out = [Part(text: L("ge.why.sbt", en: "Summit Beat Tracker"),
                        help: L("ge.why.sbtHelp", en: "A neural tracker finds the beats, then each one is placed on the audio to the sample.{n}",
                                ["n": w.beats.map { " " + L("ge.why.beats", en: "{b} beats.", ["b": $0]) } ?? ""]))]
        switch w.klass {
        case "machine_tight":
            out.append(Part(text: L("ge.why.tight", en: "machine-tight"),
                            help: L("ge.why.tightHelp", en: "The tempo is held exactly (drum machine, sequencer): the grid is straight lines of constant tempo.")))
        case "live_drifting":
            out.append(Part(text: L("ge.why.live", en: "live (tempo moves)"),
                            help: L("ge.why.liveHelp", en: "The tempo moves like a played performance: the dynamic grid has a marker on every beat.")))
        case "unsure":
            out.append(Part(text: L("ge.why.unsure", en: "unsure"),
                            help: L("ge.why.unsureHelp", en: "Few clear hits to lock onto{r}: check this grid by ear with Click.",
                                    ["r": w.reason.map { " (\($0))" } ?? ""]),
                            warn: true))
        default: break
        }
        if w.bar?.doubtful == true {
            out.append(Part(text: L("ge.why.bar", en: "check beat 1"),
                            help: L("ge.why.barHelp", en: "The beats are fine, but which one starts the bar was a close call. Check it by ear with Click, and move the downbeat if it is off."),
                            warn: true))
        }
        if let u = w.unsureMarkers, u > 0, w.klass != "unsure" {
            out.append(Part(text: L("ge.why.unsureBeats", en: u == 1 ? "1 unsure beat" : "{u} unsure beats", ["u": u]),
                            help: L("ge.why.unsureBeatsHelp", en: "Beats in passages without clear hits (breakdowns, intros): placed by carrying the tempo across. Shown gray in the deck's waveform.")))
        }
        if let c = w.static?.confidence {
            let poor = c < PerformTrackInfo.poorStaticFit
            out.append(Part(text: L(poor ? "ge.why.staticPoor" : "ge.why.static", en: poor ? "static grid fits poorly ({c})" : "static grid fits ({c})", ["c": String(format: "%.2f", c)]),
                            help: L("ge.why.staticHelp", en: "Static grid confidence: the share of this track's beats within 10 ms of one constant tempo{b}. Below {t} a deck dims STATIC, because DYNAMIC follows the beats better.",
                                    ["b": w.static?.bpm.map { String(format: " (%.2f BPM)", $0) } ?? "", "t": String(format: "%.1f", PerformTrackInfo.poorStaticFit)]),
                            warn: poor))
        } else {
            out.append(Part(text: L("ge.why.constant", en: "one constant tempo"),
                            help: L("ge.why.constantHelp", en: "The whole track holds one tempo, so the static and dynamic grids are the same grid.")))
        }
        return out
    }
}
