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

    static var headThis: String { L("ge.why.this", en: "THIS GRID", ja: "このグリッド") }
    static var headAnalysed: String { L("ge.why.analysed", en: "ANALYSED GRID", ja: "解析したグリッド") }

    static func parts(_ w: BeatGridWhy?) -> [Part] {
        guard let w, let path = w.path else {
            return [Part(text: L("ge.why.none", en: "Basic tracker (analysed without the neural model)", ja: "基本トラッカー（ニューラルモデルなしで解析）"),
                         help: L("ge.why.noneHelp", en: "This grid has no stored explanation: it was analysed by the basic tracker, or before the Summit Beat Tracker existed. Settings › Library database › Beat grids shows which tracker runs now.",
                                 ja: "このグリッドには説明がありません：基本トラッカー、または Summit Beat Tracker 以前の解析です。現在のトラッカーは 設定 › ライブラリ データベース › ビートグリッド で確認できます。"))]
        }
        if path != "sbt" {
            let reason = w.fallback ?? "?"
            return [Part(text: L("ge.why.fallback", en: "Basic tracker — the Summit Beat Tracker gave no usable grid: {r}", ja: "基本トラッカー — Summit Beat Tracker は使えるグリッドを出せませんでした：{r}", ["r": reason]),
                         help: L("ge.why.fallbackHelp", en: "The neural tracker failed or found too little on this track, so the basic tracker's grid was stored instead. Check it by ear with Click.",
                                 ja: "ニューラルトラッカーが失敗したか、この曲では十分に検出できなかったため、基本トラッカーのグリッドを保存しました。クリックで耳で確認してください。"),
                         warn: true)]
        }
        var out = [Part(text: L("ge.why.sbt", en: "Summit Beat Tracker", ja: "Summit Beat Tracker"),
                        help: L("ge.why.sbtHelp", en: "A neural tracker finds the beats, then each one is placed on the audio to the sample.{n}",
                                ja: "ニューラルトラッカーが拍を見つけ、各拍をサンプル精度で音に合わせます。{n}",
                                ["n": w.beats.map { " " + L("ge.why.beats", en: "{b} beats.", ja: "{b} 拍。", ["b": $0]) } ?? ""]))]
        switch w.klass {
        case "machine_tight":
            out.append(Part(text: L("ge.why.tight", en: "machine-tight", ja: "機械的に一定"),
                            help: L("ge.why.tightHelp", en: "The tempo is held exactly (drum machine, sequencer): the grid is straight lines of constant tempo.", ja: "テンポが正確に一定（ドラムマシン・シーケンサー）：グリッドは一定テンポの直線です。")))
        case "live_drifting":
            out.append(Part(text: L("ge.why.live", en: "live (tempo moves)", ja: "生演奏（テンポが動く）"),
                            help: L("ge.why.liveHelp", en: "The tempo moves like a played performance: the dynamic grid has a marker on every beat.", ja: "演奏のようにテンポが動きます：可変グリッドは各拍にマーカーがあります。")))
        case "unsure":
            out.append(Part(text: L("ge.why.unsure", en: "unsure", ja: "不確か"),
                            help: L("ge.why.unsureHelp", en: "Few clear hits to lock onto{r}: check this grid by ear with Click.", ja: "合わせる明確な打音が少ない{r}：クリックで耳で確認してください。",
                                    ["r": w.reason.map { " (\($0))" } ?? ""]),
                            warn: true))
        default: break
        }
        if let u = w.unsureMarkers, u > 0, w.klass != "unsure" {
            out.append(Part(text: L("ge.why.unsureBeats", en: u == 1 ? "1 unsure beat" : "{u} unsure beats", ja: "不確かな拍 {u}", ["u": u]),
                            help: L("ge.why.unsureBeatsHelp", en: "Beats in passages without clear hits (breakdowns, intros): placed by carrying the tempo across. Shown grey in the deck's waveform.", ja: "明確な打音のない区間（ブレイク・イントロ）の拍：テンポを引き継いで配置。デッキの波形では灰色で表示されます。")))
        }
        if let c = w.static?.confidence {
            let poor = c < PerformTrackInfo.poorStaticFit
            out.append(Part(text: L(poor ? "ge.why.staticPoor" : "ge.why.static", en: poor ? "static grid fits poorly ({c})" : "static grid fits ({c})",
                                    ja: poor ? "固定グリッドは合わない（{c}）" : "固定グリッドは合う（{c}）", ["c": String(format: "%.2f", c)]),
                            help: L("ge.why.staticHelp", en: "Static grid confidence: the share of this track's beats within 10 ms of one constant tempo{b}. Below {t} a deck dims STATIC, because DYNAMIC follows the beats better.",
                                    ja: "固定グリッドの確度：一定テンポ{b}から 10 ms 以内にある拍の割合。{t} 未満ではデッキの「固定」が薄く表示されます（可変のほうが拍に合います）。",
                                    ["b": w.static?.bpm.map { String(format: " (%.2f BPM)", $0) } ?? "", "t": String(format: "%.1f", PerformTrackInfo.poorStaticFit)]),
                            warn: poor))
        } else {
            out.append(Part(text: L("ge.why.constant", en: "one constant tempo", ja: "一定テンポ"),
                            help: L("ge.why.constantHelp", en: "The whole track holds one tempo, so the static and dynamic grids are the same grid.", ja: "曲全体が一定テンポなので、固定と可変は同じグリッドです。")))
        }
        return out
    }
}
