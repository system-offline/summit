import Foundation
import PerformEngine
import SummitUI

/// [fidelity] Fidelity ledger strings (EN / JA). Every line is a number, a one-line plain explanation and, where
/// there is one, a suggestion. Numbers come from the engine (perform/engine/src/fidelity.rs `Item`).
@MainActor
enum FidS {
    private static func t(_ k: String, _ en: String, _ ja: String, _ v: [String: CustomStringConvertible] = [:]) -> String {
        L("fidelity." + k, en: en, ja: ja, v)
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

    static var title: String { t("title", "Fidelity", "音質") }
    static func deckTitle(_ d: Int) -> String { t("deckTitle", "Deck {d} · what costs quality now", "デッキ {d}・いま音質を下げているもの", ["d": performDeckLetter(d)]) }
    static var masterTitle: String { t("masterTitle", "Master · what costs quality now", "マスター・いま音質を下げているもの") }
    static var clean: String { t("clean", "Nothing is costing quality on this deck right now.", "このデッキで音質を下げているものはありません。") }
    static var masterClean: String { t("masterClean", "Master clean: no overs, no limiting, headroom over 1 dB.", "マスターは問題なし：オーバーなし・リミットなし・ヘッドルーム1 dB以上。") }
    static var empty: String { t("empty", "Load a track to see what its source and the deck's processing cost.", "曲を読み込むと、ソースとデッキ処理による音質の損失が表示されます。") }
    static var info: String { t("info", "Information (not a cost worth acting on)", "情報（対処の必要なし）") }
    static var source: String { t("source", "Source", "ソース") }
    static var chain: String { t("chain", "Rate chain", "サンプルレート") }
    static var meters: String { t("meters", "Meters", "メーター") }
    static var analysing: String { t("analysing", "Measuring the source (decoding the file once; stored afterwards)…", "ソースを測定中（ファイルを一度デコードし、以後は保存）…") }
    static var remeasure: String { t("remeasure", "Measure again", "再測定") }
    static var noLibrary: String { t("noLibrary", "Library database not open: no source analysis", "ライブラリDBが開いていないため、ソース分析なし") }
    static func measuredIn(_ ms: Double) -> String { t("measuredIn", "measured now in {ms} ms, stored in the library", "{ms} ms で測定し、ライブラリに保存", ["ms": Int(ms.rounded())]) }
    static var fromLibrary: String { t("fromLibrary", "from the library", "ライブラリから") }
    static var rankHelp: String { t("rankHelp", "Largest cost first: severity from the numbers × a fixed weight per kind (table in perform/engine/src/fidelity.rs). Red ≥ 0.55, amber ≥ 0.20.", "影響の大きい順：数値から求めた深刻度 × 種類ごとの重み（perform/engine/src/fidelity.rs の表）。赤 ≥ 0.55、黄 ≥ 0.20。") }
    static func dotHelp(_ level: String, _ top: String?) -> String {
        switch level {
        case "red": return t("dotRed", "Fidelity: {top}. Click for why.", "音質：{top}。クリックで詳細。", ["top": top ?? ""])
        case "amber": return t("dotAmber", "Fidelity: {top}. Click for why.", "音質：{top}。クリックで詳細。", ["top": top ?? ""])
        default: return t("dotClean", "Fidelity: nothing costing quality. Click for the numbers.", "音質：問題なし。クリックで数値を表示。")
        }
    }

    // MARK: source summary

    static func sourceSummary(_ s: FidelitySource) -> String {
        var parts = [codecName(s.codec)]
        if !s.lossless, let k = s.bitrateKbps ?? s.labelKbps.map(Double.init) {
            parts.append("\(Int(k.rounded())) kbps" + (s.bitrateMode == "vbr" ? " VBR" : ""))
        }
        parts.append(khz(Double(s.sampleRate)) + " kHz" + (s.bits.map { " / \($0)-bit" } ?? ""))
        parts.append(s.lossless ? t("lossless", "lossless", "ロスレス") : t("lossy", "lossy", "ロッシー"))
        return parts.joined(separator: " · ")
    }

    static func sourceBand(_ s: FidelitySource) -> String {
        if let c = s.cutoffHz {
            return t("bandCut", "Content stops at {k} kHz ({drop} dB cliff)", "{k} kHz より上に成分なし（{drop} dB の急峻な落ち込み）",
                     ["k": khz(c), "drop": Int((s.cutoffDropDb ?? 0).rounded())])
        }
        return t("bandFull", "Full band: content to {k} kHz, no cliff", "全帯域：{k} kHz まで成分あり、急峻な落ち込みなし", ["k": khz(s.bandwidthHz ?? 0)])
    }

    static func sourcePeaks(_ s: FidelitySource) -> String {
        var p = [t("srcTP", "{tp} dBTP true peak", "トゥルーピーク {tp} dBTP", ["tp": db1(s.truePeakDbtp ?? -200)]),
                 t("srcSP", "{sp} dBFS sample peak", "サンプルピーク {sp} dBFS", ["sp": db1(s.samplePeakDbfs ?? -200)])]
        if let l = s.integratedLufs {
            p.append(t("srcLUFS", "{l} LUFS integrated ({src})", "統合ラウドネス {l} LUFS（{src}）",
                       ["l": db1(l), "src": s.lufsSource == "library" ? fromLibrary : t("measured", "measured", "測定")]))
        }
        if (s.overs ?? 0) > 0 || (s.clippedRuns ?? 0) > 0 {
            p.append(t("srcOvers", "{o} inter-sample overs, {r} clipped runs", "インターサンプルオーバー {o}、クリップ {r} 箇所", ["o": s.overs ?? 0, "r": s.clippedRuns ?? 0]))
        }
        return p.joined(separator: " · ")
    }

    static func transcode(_ s: FidelitySource) -> String? {
        guard s.transcode != nil, let c = s.cutoffHz else { return nil }
        if s.lossless {
            return t("transLossless", "Lossless file, but content stops at {k} kHz: likely made from a lossy source", "ロスレスファイルだが {k} kHz より上に成分なし：ロッシー音源から作られた可能性が高い", ["k": khz(c)])
        }
        let label = s.labelKbps.map(Double.init) ?? s.bitrateKbps ?? 0
        return t("transLossy", "{kbps} kbps label, content stops at {k} kHz: likely transcoded from a lower bitrate", "{kbps} kbps 表記だが {k} kHz より上に成分なし：低ビットレートからの再エンコードの可能性が高い",
                 ["kbps": Int(label.rounded()), "k": khz(c)])
    }

    // MARK: one line per kind

    static func line(_ it: FidelityItem, source: FidelitySource? = nil, report: Bool = false) -> Line {
        let v = it.value, a = it.a ?? 0, b = it.b ?? 0
        switch it.kind {
        case "stretch":
            if abs(v) < 0.05 {
                return Line(title: t("stretch0", "Keylock on at {p} %: the stretcher is still in the path", "キーロック ON（{p} %）：タイムストレッチが経路に入っています", ["p": signed1(v)]),
                            why: t("stretch0Why", "{algo}: even at 1× it smears transients slightly.", "{algo}：1倍でもトランジェントがわずかに鈍ります。", ["algo": it.text ?? ""]),
                            fix: t("stretch0Fix", "Turn keylock off when the tempo is untouched.", "テンポを変えていないならキーロックをOFFに。"))
            }
            return Line(title: t("stretch", "{p} % stretch with keylock ({algo})", "キーロックで {p} % ストレッチ（{algo}）", ["p": signed1(v), "algo": it.text ?? ""]),
                        why: t("stretchWhy", "Time-stretch smears transients and makes sustained pads phasey; it grows with the ratio.", "タイムストレッチはアタックを鈍らせ、持続するパッドを位相的に濁らせます。比率が大きいほど悪化。"),
                        fix: t("stretchFix", "Turn keylock off, or use a version closer to this tempo.", "キーロックをOFFにするか、テンポの近いバージョンを使う。"))
        case "varispeed":
            return Line(title: t("vari", "{p} % varispeed: pitch {st}", "{p} % バリスピード：ピッチ {st}", ["p": signed1(v), "st": semis(a)]),
                        why: t("variWhy", "Clean resampling ({algo}); the key moves with the tempo.", "クリーンなリサンプリング（{algo}）。キーはテンポと一緒に動きます。", ["algo": it.text ?? ""]),
                        fix: nil)
        case "key_shift":
            return Line(title: t("key", "Key shift {st}", "キーシフト {st}", ["st": semis(v)]),
                        why: t("keyWhy", "Pitch shift through the stretcher: formants move, vocals and pads sound less natural.", "ストレッチャーによるピッチシフト：フォルマントが動き、ボーカルやパッドが不自然に。"),
                        fix: t("keyFix", "Use a version in the target key, or shift by fewer semitones.", "目的のキーのバージョンを使うか、シフト量を減らす。"))
        case "stems":
            let title = v > 0 ? t("stems", "Stems: {n} of 4 muted", "ステム：4本中 {n} 本ミュート", ["n": Int(v)])
                              : t("stemsLevel", "Stems in use (lowest at {l} %)", "ステム使用中（最低 {l} %）", ["l": Int((a * 100).rounded())])
            return Line(title: title,
                        why: t("stemsWhy", "Separated audio ({model}): bleed and watery highs while any stem is off.", "分離された音声（{model}）：ステムを外している間は滲みや水っぽい高域が出ます。", ["model": it.text ?? ""]),
                        fix: t("stemsFix", "Bring all stems back when you don't need the separation.", "分離が不要なら全ステムを戻す。"))
        case "fx":
            return Line(title: t("fx", "{name} in the path", "{name} が経路に入っています", ["name": it.text ?? "FX"]),
                        why: t("fxWhy", "Effect processing changes the signal by design.", "エフェクトは意図的に信号を変えます。"), fix: nil)
        case "source_cutoff":
            let title = t("cutoff", "Source content stops at {k} kHz", "ソースは {k} kHz より上に成分なし", ["k": f1(v / 1000)])
            let note = source.flatMap(transcode)
            return Line(title: title + (note == nil && source?.codec == "mp3" ? " (MP3 \(source?.labelKbps ?? Int((source?.bitrateKbps ?? 0).rounded())) kbps)" : ""),
                        why: note ?? t("cutoffWhy", "A {drop} dB cliff: the top octave is missing; hats and air sound dull on a big system.", "{drop} dB の急峻な落ち込み：最上オクターブが欠け、大きなシステムではハットや空気感が鈍く聞こえます。", ["drop": Int(a.rounded())]),
                        fix: t("cutoffFix", "Find a lossless or higher-bitrate copy.", "ロスレスか高ビットレートの音源を探す。"))
        case "source_lossy":
            let label = it.a.map { Int($0) }
            let mode = b == 1 ? " VBR" : ""
            let title = t("lossyT", "{codec} {kbps} kbps{mode}", "{codec} {kbps} kbps{mode}",
                          ["codec": codecName(it.text ?? ""), "kbps": Int(v.rounded()), "mode": mode])
                + (label.map { abs(Double($0) - v) > 8 ? " " + t("label", "(label {l})", "（表記 {l}）", ["l": $0]) : "" } ?? "")
            return Line(title: title,
                        why: t("lossyWhy", "Lossy coding: pre-echo and swirly highs, most audible loud.", "ロッシー圧縮：プリエコーや濁った高域。大音量で目立ちます。"),
                        fix: v < 250 ? t("lossyFix", "Find a 256–320 kbps or lossless copy.", "256–320 kbps かロスレスの音源を探す。") : nil)
        case "source_rate":
            return Line(title: t("rate", "Source {k} kHz / {b}-bit", "ソース {k} kHz / {b} bit", ["k": khz(v), "b": Int(a)]),
                        why: t("rateWhy", "Below CD quality: less bandwidth or more noise.", "CD品質未満：帯域が狭いかノイズが多い。"),
                        fix: t("rateFix", "Find a 44.1 kHz / 16-bit or better copy.", "44.1 kHz / 16 bit 以上の音源を探す。"))
        case "source_clip":
            return Line(title: t("clip", "Source peaks {tp} dBTP: {o} inter-sample overs, {r} clipped runs", "ソースのピーク {tp} dBTP：インターサンプルオーバー {o}、クリップ {r} 箇所", ["tp": db1(v), "o": Int(a), "r": Int(b)]),
                        why: t("clipWhy", "Mastered hot: the clipping is in the file.", "マスタリングで音圧が高く、クリップがファイル自体にあります。"),
                        fix: t("clipFix", "Keep this channel a little lower than the others.", "このチャンネルを他より少し下げる。"))
        case "channel_hot":
            return Line(title: t("hot", "Channel peaks {tp} dBTP (pre-fader, last 10 s)", "チャンネルのピーク {tp} dBTP（フェーダー前、直近10秒）", ["tp": db1(v)]),
                        why: t("hotWhy", "Two hot channels sum to overs on the master.", "音の大きいチャンネル2本の合計でマスターがオーバーします。"),
                        fix: t("hotFix", "Lower the channel fader or EQ.", "チャンネルフェーダーかEQを下げる。"))
        case "file_src":
            return Line(title: t("fileSrc", "{a} → {b} kHz SRC at load", "読み込み時に {a} → {b} kHz 変換", ["a": khz(v), "b": khz(a)]),
                        why: t("fileSrcWhy", "{algo}: transparent.", "{algo}：透明。", ["algo": it.text ?? ""]), fix: nil)
        case "output_src":
            return Line(title: t("outSrc", "{a} → {b} kHz SRC at the output ({algo})", "出力で {a} → {b} kHz 変換（{algo}）", ["a": khz(v), "b": khz(a), "algo": it.text ?? ""]),
                        why: t("outSrcWhy", "The device refused the engine rate; this converter adds images and aliasing near −45 dB on everything.", "デバイスがエンジンのレートを受け付けないため、全体に −45 dB 付近のイメージ／エイリアスが加わります。"),
                        fix: t("outSrcFix", "Set the device to {a} kHz in Audio MIDI Setup.", "Audio MIDI 設定でデバイスを {a} kHz に。", ["a": khz(v)]))
        case "master_overs" where report:
            return Line(title: t("oversR", "Master {tp} dBTP: {n} inter-sample overs", "マスター {tp} dBTP：インターサンプルオーバー {n} 回", ["tp": db1(v), "n": Int(a)]), why: "", fix: nil)
        case "record_clip" where report:
            return Line(title: t("recClipR", "{n} clips in the {b}-bit recording", "{b} bit 録音で {n} 回クリップ", ["n": Int(v), "b": Int(a)]), why: "", fix: nil)
        case "master_overs":
            let when = it.b.map { $0 < 1 ? t("agoNow", ", still now", "、現在も発生中") : t("ago", ", the last {s} s ago", "、最後は {s} 秒前", ["s": Int($0.rounded())]) } ?? ""
            return Line(title: t("overs", "Master {tp} dBTP: {n} inter-sample overs in the last minute{when}", "マスター {tp} dBTP：直近1分でインターサンプルオーバー {n} 回{when}", ["tp": db1(v), "n": Int(a), "when": when]),
                        why: t("oversWhy", "Overs clip in every DAC, encoder and recording.", "オーバーはDAC・エンコーダー・録音すべてでクリップします。"),
                        fix: t("oversFix", "Pull the channel or master faders down 1–2 dB.", "チャンネルかマスターを 1–2 dB 下げる。"))
        case "master_headroom":
            return Line(title: t("headroom", "Master {tp} dBTP: under 1 dB of headroom", "マスター {tp} dBTP：ヘッドルーム 1 dB 未満", ["tp": db1(v)]),
                        why: t("headroomWhy", "One hot transition away from overs.", "盛り上がるミックス一つでオーバーします。"),
                        fix: t("oversFix", "Pull the channel or master faders down 1–2 dB.", "チャンネルかマスターを 1–2 dB 下げる。"))
        case "limiter":
            return Line(title: t("limiter", "Output soft clip engaged {n}× ({ms} ms) in the last minute", "直近1分で出力ソフトクリップが {n} 回（{ms} ms）作動", ["n": Int(v), "ms": Int(a.rounded())]),
                        why: t("limiterWhy", "Above −0.9 dBFS the output waveshaper adds distortion.", "−0.9 dBFS を超えると出力のウェーブシェイパーが歪みを加えます。"),
                        fix: t("limiterFix", "Lower the master or headphone level.", "マスターかヘッドホンの音量を下げる。"))
        case "record_clip":
            return Line(title: t("recClip", "{n} clips in the {b}-bit recording (last minute)", "{b} bit 録音で直近1分に {n} 回クリップ", ["n": Int(v), "b": Int(a)]),
                        why: t("recClipWhy", "Samples over 0 dBFS are flat-topped for good in an integer file.", "整数形式のファイルでは 0 dBFS を超えたサンプルは永久に潰れます。"),
                        fix: t("recClipFix", "Pull the master down, or record 32-bit float.", "マスターを下げるか、32 bit float で録音する。"))
        case "record_format":
            let fmt = b == 1 ? t("float", "32-bit float", "32 bit float") : "\(Int(v))-bit"
            return Line(title: t("recFmt", "Recording {fmt}/{k} kHz {ext}", "録音 {fmt}/{k} kHz {ext}", ["fmt": fmt, "k": khz(a), "ext": (it.text ?? "").uppercased()]),
                        why: v <= 16 ? t("rec16Why", "16-bit without dither: quantisation distortion near −96 dBFS.", "ディザなし16 bit：−96 dBFS 付近に量子化歪み。")
                                      : t("recOkWhy", "Lossless, enough resolution.", "ロスレス、十分な解像度。"),
                        fix: v <= 16 ? t("rec16Fix", "Record 24-bit or 32-bit float.", "24 bit か 32 bit float で録音する。") : nil)
        default:
            return Line(title: it.kind, why: "", fix: nil)
        }
    }

    // MARK: master line + recordings

    static func masterLine(_ m: FidelityMaster) -> String {
        var p = [t("mTP", "{tp} dBTP", "{tp} dBTP", ["tp": db1(Double(m.tp10s))])]
        p.append(t("mLUFS", "{l} LUFS-S", "{l} LUFS-S", ["l": db1(Double(m.lufsS))]))
        if m.overs60s > 0 { p.append(t("mOvers", "{n} overs/min", "オーバー {n}/分", ["n": m.overs60s])) }
        return p.joined(separator: " · ")
    }
    static var masterLineHelp: String { t("mHelp", "Master true peak (last 10 s, BS.1770, 4× oversampled) and short-term loudness (3 s). Click for what costs quality on the master.", "マスターのトゥルーピーク（直近10秒、BS.1770、4倍オーバーサンプリング）とショートタームラウドネス（3秒）。クリックで詳細。") }
    static func metersLine(_ m: FidelityMaster) -> String {
        t("metersLine", "True peak {t10} dBTP (10 s) · {t60} dBTP (60 s) · {o} overs · {lm} LUFS-M · {ls} LUFS-S",
          "トゥルーピーク {t10} dBTP（10秒）・{t60} dBTP（60秒）・オーバー {o}・{lm} LUFS-M・{ls} LUFS-S",
          ["t10": db1(Double(m.tp10s)), "t60": db1(Double(m.tp60s)), "o": m.overs60s, "lm": db1(Double(m.lufsM)), "ls": db1(Double(m.lufsS))])
    }
    static func chainLine(file: Int?, engine: Int, device: Int?) -> String {
        let f = file.map { khz(Double($0)) + " kHz " + t("file", "file", "ファイル") + " → " } ?? ""
        return f + khz(Double(engine)) + " kHz " + t("engine", "engine", "エンジン") + " → " + (device.map { khz(Double($0)) + " kHz " } ?? "— ") + t("device", "device", "デバイス")
    }
    static func channelPeak(_ d: FidelityDeck) -> String {
        t("chPeak", "Channel (pre-fader) {t10} dBTP (10 s) · {t60} dBTP (60 s)", "チャンネル（フェーダー前）{t10} dBTP（10秒）・{t60} dBTP（60秒）",
          ["t10": db1(Double(d.tp10s)), "t60": db1(Double(d.tp60s))])
    }
    static var deckWord: String { t("deckWord", "Deck", "デッキ") }
    static var masterWord: String { t("masterWord", "Master", "マスター") }

    static var reportTitle: String { t("reportTitle", "Fidelity report", "音質レポート") }
    static func reportSummary(_ r: FidelityReport) -> String {
        t("reportSummary", "{l} LUFS integrated · {tp} dBTP true peak · {o} overs · {c} clips · red {red} · amber {amber}",
          "統合 {l} LUFS・トゥルーピーク {tp} dBTP・オーバー {o}・クリップ {c}・赤 {red}・黄 {amber}",
          ["l": db1(r.integratedLufs), "tp": db1(r.truePeakDbtp), "o": r.overs, "c": r.clipEvents, "red": dur(r.redS), "amber": dur(r.amberS)])
    }
    static var reportClean: String { t("reportClean", "No moments worth noting: no overs, no clips, nothing amber or red.", "特記事項なし：オーバー・クリップなし、黄や赤の時間もなし。") }
    static var reportWorst: String { t("reportWorst", "Worst moments (click to seek in the recording)", "最悪の瞬間（クリックで録音内を再生）") }
    static func dur(_ s: Double) -> String { s < 60 ? "\(Int(s.rounded())) s" : String(format: "%d:%02d", Int(s) / 60, Int(s) % 60) }
    static func at(_ s: Double) -> String { String(format: "%d:%02d", Int(s) / 60, Int(s) % 60) }
}
