import Foundation
import PerformEngine
import SummitUI

/// [fidelity] Fidelity ledger strings (EN / JA). Every line is a number, a one-line plain explanation and, where
/// there is one, a suggestion. Numbers come from the engine (perform/engine/src/fidelity.rs `Item`).
@MainActor
enum FidS {
    private static func t(_ k: String, _ en: String, _ v: [String: CustomStringConvertible] = [:]) -> String {
        L("fidelity." + k, en: en, v)
    }

    struct Line { var title: String; var why: String; var fix: String? }

    static func f1(_ x: Double) -> String { String(format: "%.1f", x) }
    static func f2(_ x: Double) -> String { String(format: "%.2f", x) }
    static func signed1(_ x: Double) -> String { String(format: "%+.1f", x).replacingOccurrences(of: "-", with: "−") }
    /// dB with an explicit sign above zero (+0.4 dBTP is an over; −0.4 is not).
    static func db1(_ x: Double) -> String { x <= -150 ? "−∞" : String(format: x > 0.05 ? "%+.1f" : "%.1f", x).replacingOccurrences(of: "-", with: "−") }
    static func khz(_ hz: Double) -> String {
        let k = hz / 1000
        return abs(k - k.rounded()) < 0.05 ? String(format: "%.0f", k) : String(format: "%.1f", k)
    }
    /// Semitones as "+1 st 25 ct" / "−0 st 50 ct".
    static func semis(_ s: Double) -> String {
        let sign = s < 0 ? "−" : "+"
        let a = abs(s)
        var st = Int(a.rounded(.down))
        var ct = Int(((a - Double(st)) * 100).rounded())
        if ct == 100 { st += 1; ct = 0 }
        return ct == 0 ? "\(sign)\(st) st" : "\(sign)\(st) st \(ct) ct"
    }
    static func codecName(_ c: String) -> String {
        switch c {
        case "mp3": return "MP3"
        case "aac": return "AAC"
        case "he-aac": return "HE-AAC"
        case "alac": return "ALAC"
        case "flac": return "FLAC"
        case "pcm": return "PCM (WAV/AIFF)"
        default: return c.uppercased()
        }
    }

    // MARK: titles

    static var title: String { t("title", "Fidelity") }
    static func deckTitle(_ d: Int) -> String { t("deckTitle", "Deck {d} · what costs quality now", ["d": performDeckLetter(d)]) }
    static var masterTitle: String { t("masterTitle", "Master · what costs quality now") }
    static var clean: String { t("clean", "Nothing is costing quality on this deck right now.") }
    static var masterClean: String { t("masterClean", "Master clean: no overs, no limiting, headroom over 1 dB.") }
    static var empty: String { t("empty", "Load a track to see what its source and the deck's processing cost.") }
    static var info: String { t("info", "Information (not a cost worth acting on)") }
    static var source: String { t("source", "Source") }
    static var chain: String { t("chain", "Rate chain") }
    static var meters: String { t("meters", "Meters") }
    static var analysing: String { t("analysing", "Measuring the source (decoding the file once; stored afterwards)…") }
    static var remeasure: String { t("remeasure", "Measure again") }
    static var noLibrary: String { t("noLibrary", "Library database not open: no source analysis") }
    static func measuredIn(_ ms: Double) -> String { t("measuredIn", "measured now in {ms} ms, stored in the library", ["ms": Int(ms.rounded())]) }
    static var fromLibrary: String { t("fromLibrary", "from the library") }
    static var rankHelp: String { t("rankHelp", "Largest cost first: severity from the numbers × a fixed weight per kind (table in perform/engine/src/fidelity.rs). Red ≥ 0.55, amber ≥ 0.20.") }
    static func dotHelp(_ level: String, _ top: String?) -> String {
        switch level {
        case "red": return t("dotRed", "Fidelity: {top}. Click for why.", ["top": top ?? ""])
        case "amber": return t("dotAmber", "Fidelity: {top}. Click for why.", ["top": top ?? ""])
        default: return t("dotClean", "Fidelity: nothing costing quality. Click for the numbers.")
        }
    }

    // MARK: source summary

    static func sourceSummary(_ s: FidelitySource) -> String {
        var parts = [codecName(s.codec)]
        if !s.lossless, let k = s.bitrateKbps ?? s.labelKbps.map(Double.init) {
            parts.append("\(Int(k.rounded())) kbps" + (s.bitrateMode == "vbr" ? " VBR" : ""))
        }
        parts.append(khz(Double(s.sampleRate)) + " kHz" + (s.bits.map { " / \($0)-bit" } ?? ""))
        parts.append(s.lossless ? t("lossless", "lossless") : t("lossy", "lossy"))
        return parts.joined(separator: " · ")
    }

    static func sourceBand(_ s: FidelitySource) -> String {
        if let c = s.cutoffHz {
            return t("bandCut", "Content stops at {k} kHz ({drop} dB cliff)",
                     ["k": khz(c), "drop": Int((s.cutoffDropDb ?? 0).rounded())])
        }
        return t("bandFull", "Full band: content to {k} kHz, no cliff", ["k": khz(s.bandwidthHz ?? 0)])
    }

    static func sourcePeaks(_ s: FidelitySource) -> String {
        var p = [t("srcTP", "{tp} dBTP true peak", ["tp": db1(s.truePeakDbtp ?? -200)]),
                 t("srcSP", "{sp} dBFS sample peak", ["sp": db1(s.samplePeakDbfs ?? -200)])]
        if let l = s.integratedLufs {
            p.append(t("srcLUFS", "{l} LUFS integrated ({src})",
                       ["l": db1(l), "src": s.lufsSource == "library" ? fromLibrary : t("measured", "measured")]))
        }
        if (s.overs ?? 0) > 0 || (s.clippedRuns ?? 0) > 0 {
            p.append(t("srcOvers", "{o} inter-sample overs, {r} clipped runs", ["o": s.overs ?? 0, "r": s.clippedRuns ?? 0]))
        }
        return p.joined(separator: " · ")
    }

    static func transcode(_ s: FidelitySource) -> String? {
        guard s.transcode != nil, let c = s.cutoffHz else { return nil }
        if s.lossless {
            return t("transLossless", "Lossless file, but content stops at {k} kHz: likely made from a lossy source", ["k": khz(c)])
        }
        let label = s.labelKbps.map(Double.init) ?? s.bitrateKbps ?? 0
        return t("transLossy", "{kbps} kbps label, content stops at {k} kHz: likely transcoded from a lower bitrate",
                 ["kbps": Int(label.rounded()), "k": khz(c)])
    }

    // MARK: one line per kind

    static func line(_ it: FidelityItem, source: FidelitySource? = nil, report: Bool = false) -> Line {
        let v = it.value, a = it.a ?? 0, b = it.b ?? 0
        switch it.kind {
        case "stretch":
            if abs(v) < 0.05 {
                return Line(title: t("stretch0", "Keylock on at {p} %: the stretcher is still in the path", ["p": signed1(v)]),
                            why: t("stretch0Why", "{algo}: even at 1× it smears transients slightly.", ["algo": it.text ?? ""]),
                            fix: t("stretch0Fix", "Turn keylock off when the tempo is untouched."))
            }
            return Line(title: t("stretch", "{p} % stretch with keylock ({algo})", ["p": signed1(v), "algo": it.text ?? ""]),
                        why: t("stretchWhy", "Time-stretch smears transients and makes sustained pads phasey; it grows with the ratio."),
                        fix: t("stretchFix", "Turn keylock off, or use a version closer to this tempo."))
        case "varispeed":
            return Line(title: t("vari", "{p} % varispeed: pitch {st}", ["p": signed1(v), "st": semis(a)]),
                        why: t("variWhy", "Clean resampling ({algo}); the key moves with the tempo.", ["algo": it.text ?? ""]),
                        fix: nil)
        case "key_shift":
            return Line(title: t("key", "Key shift {st}", ["st": semis(v)]),
                        why: t("keyWhy", "Pitch shift through the stretcher: formants move, vocals and pads sound less natural."),
                        fix: t("keyFix", "Use a version in the target key, or shift by fewer semitones."))
        case "stems":
            let title = v > 0 ? t("stems", "Stems: {n} of 4 muted", ["n": Int(v)])
                              : t("stemsLevel", "Stems in use (lowest at {l} %)", ["l": Int((a * 100).rounded())])
            return Line(title: title,
                        why: t("stemsWhy", "Separated audio ({model}): bleed and watery highs while any stem is off.", ["model": it.text ?? ""]),
                        fix: t("stemsFix", "Bring all stems back when you don't need the separation."))
        case "fx":
            return Line(title: t("fx", "{name} in the path", ["name": it.text ?? "FX"]),
                        why: t("fxWhy", "Effect processing changes the signal by design."), fix: nil)
        case "source_cutoff":
            let title = t("cutoff", "Source content stops at {k} kHz", ["k": f1(v / 1000)])
            let note = source.flatMap(transcode)
            return Line(title: title + (note == nil && source?.codec == "mp3" ? " (MP3 \(source?.labelKbps ?? Int((source?.bitrateKbps ?? 0).rounded())) kbps)" : ""),
                        why: note ?? t("cutoffWhy", "A {drop} dB cliff: the top octave is missing; hats and air sound dull on a big system.", ["drop": Int(a.rounded())]),
                        fix: t("cutoffFix", "Find a lossless or higher-bitrate copy."))
        case "source_lossy":
            let label = it.a.map { Int($0) }
            let mode = b == 1 ? " VBR" : ""
            let title = t("lossyT", "{codec} {kbps} kbps{mode}",
                          ["codec": codecName(it.text ?? ""), "kbps": Int(v.rounded()), "mode": mode])
                + (label.map { abs(Double($0) - v) > 8 ? " " + t("label", "(label {l})", ["l": $0]) : "" } ?? "")
            return Line(title: title,
                        why: t("lossyWhy", "Lossy coding: pre-echo and swirly highs, most audible loud."),
                        fix: v < 250 ? t("lossyFix", "Find a 256–320 kbps or lossless copy.") : nil)
        case "source_rate":
            return Line(title: t("rate", "Source {k} kHz / {b}-bit", ["k": khz(v), "b": Int(a)]),
                        why: t("rateWhy", "Below CD quality: less bandwidth or more noise."),
                        fix: t("rateFix", "Find a 44.1 kHz / 16-bit or better copy."))
        case "source_clip":
            return Line(title: t("clip", "Source peaks {tp} dBTP: {o} inter-sample overs, {r} clipped runs", ["tp": db1(v), "o": Int(a), "r": Int(b)]),
                        why: t("clipWhy", "Mastered hot: the clipping is in the file."),
                        fix: t("clipFix", "Keep this channel a little lower than the others."))
        case "channel_hot":
            return Line(title: t("hot", "Channel peaks {tp} dBTP (pre-fader, last 10 s)", ["tp": db1(v)]),
                        why: t("hotWhy", "Two hot channels sum to overs on the master."),
                        fix: t("hotFix", "Lower the channel fader or EQ."))
        case "file_src":
            return Line(title: t("fileSrc", "{a} → {b} kHz SRC at load", ["a": khz(v), "b": khz(a)]),
                        why: t("fileSrcWhy", "{algo}: transparent.", ["algo": it.text ?? ""]), fix: nil)
        case "output_src":
            return Line(title: t("outSrc", "{a} → {b} kHz SRC at the output ({algo})", ["a": khz(v), "b": khz(a), "algo": it.text ?? ""]),
                        why: t("outSrcWhy", "The device refused the engine rate; this converter stays below −85 dB but rounds off the very top of the band."),
                        fix: t("outSrcFix", "Set the device to {a} kHz in Audio MIDI Setup.", ["a": khz(v)]))
        case "master_overs" where report:
            return Line(title: t("oversR", "Master {tp} dBTP: {n} inter-sample overs", ["tp": db1(v), "n": Int(a)]), why: "", fix: nil)
        case "record_clip" where report:
            return Line(title: t("recClipR", "{n} clips in the {b}-bit recording", ["n": Int(v), "b": Int(a)]), why: "", fix: nil)
        case "master_overs":
            let when = it.b.map { $0 < 1 ? t("agoNow", ", still now") : t("ago", ", the last {s} s ago", ["s": Int($0.rounded())]) } ?? ""
            return Line(title: t("overs", "Master {tp} dBTP: {n} inter-sample overs in the last minute{when}", ["tp": db1(v), "n": Int(a), "when": when]),
                        why: t("oversWhy", "Overs clip in every DAC, encoder and recording."),
                        fix: t("oversFix", "Pull the channel or master faders down 1–2 dB."))
        case "master_headroom":
            return Line(title: t("headroom", "Master {tp} dBTP: under 1 dB of headroom", ["tp": db1(v)]),
                        why: t("headroomWhy", "One hot transition away from overs."),
                        fix: t("oversFix", "Pull the channel or master faders down 1–2 dB."))
        case "limiter" where b > 0:
            return Line(title: t("limiterGR", "Limiter: up to −{gr} dB, {n}× ({ms} ms) in the last minute", ["gr": String(format: "%.1f", b), "n": Int(v), "ms": Int(a.rounded())]),
                        why: t("limiterGRWhy", "Loud tracks overlap: the peaks are turned down so nothing clips."),
                        fix: t("limiterGRFix", "Over 3 dB you may hear it: lower the master or a channel fader."))
        case "limiter":
            return Line(title: t("limiter", "Output soft clip engaged {n}× ({ms} ms) in the last minute", ["n": Int(v), "ms": Int(a.rounded())]),
                        why: t("limiterWhy", "Above −0.9 dBFS the output waveshaper adds distortion."),
                        fix: t("limiterFix", "Lower the master or headphone level."))
        case "record_clip":
            return Line(title: t("recClip", "{n} clips in the {b}-bit recording (last minute)", ["n": Int(v), "b": Int(a)]),
                        why: t("recClipWhy", "Samples over 0 dBFS are flat-topped for good in an integer file."),
                        fix: t("recClipFix", "Pull the master down, or record 32-bit float."))
        case "record_format":
            let fmt = b == 1 ? t("float", "32-bit float") : "\(Int(v))-bit"
            return Line(title: t("recFmt", "Recording {fmt}/{k} kHz {ext}", ["fmt": fmt, "k": khz(a), "ext": (it.text ?? "").uppercased()]),
                        why: v <= 16 ? t("rec16Why", "16-bit without dither: quantisation distortion near −96 dBFS.")
                                      : t("recOkWhy", "Lossless, enough resolution."),
                        fix: v <= 16 ? t("rec16Fix", "Record 24-bit or 32-bit float.") : nil)
        default:
            return Line(title: it.kind, why: "", fix: nil)
        }
    }

    // MARK: master line + recordings

    /// Clipping, or else the limiter, never both: the mixer keeps one width for it (the click shows everything).
    static func masterLine(_ m: FidelityMaster) -> String {
        var p = [t("mTP", "{tp} dBTP", ["tp": db1(Double(m.tp10s))])]
        p.append(t("mLUFS", "{l} LUFS-S", ["l": db1(Double(m.lufsS))]))
        if let g = m.grDb, g >= 0.1, m.overs60s == 0 { p.append(t("mGR", "limiter −{g} dB", ["g": String(format: "%.1f", g)])) }
        if m.overs60s > 0 { p.append(t("mOvers", "{n} overs/min", ["n": m.overs60s])) }
        return p.joined(separator: " · ")
    }
    static var masterLineHelp: String { t("mHelp", "Master true peak (last 10 s, BS.1770, 4× oversampled) and short-term loudness (3 s). Click for what costs quality on the master.") }
    static func metersLine(_ m: FidelityMaster) -> String {
        t("metersLine", "True peak {t10} dBTP (10 s) · {t60} dBTP (60 s) · {o} overs · {lm} LUFS-M · {ls} LUFS-S",
          ["t10": db1(Double(m.tp10s)), "t60": db1(Double(m.tp60s)), "o": m.overs60s, "lm": db1(Double(m.lufsM)), "ls": db1(Double(m.lufsS))])
    }
    static func chainLine(file: Int?, engine: Int, device: Int?) -> String {
        let f = file.map { khz(Double($0)) + " kHz " + t("file", "file") + " → " } ?? ""
        return f + khz(Double(engine)) + " kHz " + t("engine", "engine") + " → " + (device.map { khz(Double($0)) + " kHz " } ?? "— ") + t("device", "device")
    }
    static func channelPeak(_ d: FidelityDeck) -> String {
        let s = t("chPeak", "Channel (pre-fader) {t10} dBTP (10 s) · {t60} dBTP (60 s)",
                  ["t10": db1(Double(d.tp10s)), "t60": db1(Double(d.tp60s))])
        guard let lean = d.leanDb, lean >= 0.05 else { return s }
        return s + " · " + leanLine(lean)
    }
    /// A dynamic track's automatic gain goes past what its peaks allow; the limiter takes those peaks.
    static func leanLine(_ db: Double) -> String {
        t("leanLine", "{n} dB of this track's gain leans on the limiter", ["n": String(format: "%.1f", db)])
    }
    static var deckWord: String { t("deckWord", "Deck") }
    static var masterWord: String { t("masterWord", "Master") }

    static var reportTitle: String { t("reportTitle", "Fidelity report") }
    static func reportSummary(_ r: FidelityReport) -> String {
        t("reportSummary", "{l} LUFS integrated · {tp} dBTP true peak · {o} overs · {c} clips · red {red} · amber {amber}",
          ["l": db1(r.integratedLufs), "tp": db1(r.truePeakDbtp), "o": r.overs, "c": r.clipEvents, "red": dur(r.redS), "amber": dur(r.amberS)])
    }
    static var reportClean: String { t("reportClean", "No moments worth noting: no overs, no clips, nothing amber or red.") }
    static var reportWorst: String { t("reportWorst", "Worst moments (click to seek in the recording)") }
    static func dur(_ s: Double) -> String { s < 60 ? "\(Int(s.rounded())) s" : String(format: "%d:%02d", Int(s) / 60, Int(s) % 60) }
    static func at(_ s: Double) -> String { String(format: "%d:%02d", Int(s) / 60, Int(s) % 60) }
}
