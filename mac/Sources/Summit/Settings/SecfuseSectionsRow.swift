import AppKit
import PerformEngine
import SummitCoreKit
import SummitUI
import SwiftUI

/// [fuse] Settings › Library database › "Sections": what makes a track's sections (what the lighting follows).
/// Auto fuses Summit's two analyses with the structure model wherever the track's stems are at hand; the model
/// never separates stems for the whole library, only for a track loaded on a deck or a show being made. When the
/// model cannot run this row says why, never silently.
struct SecfuseSectionsRow: View {
    let core: SummitCore?
    @State private var st: SectionModelStatus?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let st {
                SyncOption(L("secfuse.title", en: "Sections", ja: "セクション"), subtitle: SecfuseSectionsText.line(st)) {
                    HStack(spacing: Tokens.s2) {
                        SyncLED(on: st.usesModel, busy: st.running)
                        FlatButton(L("secfuse.auto", en: "Auto", ja: "自動"), active: st.algo == "auto", compact: true) { set("auto") }
                            .tip(L("secfuse.autoTip", en: "Summit's analysis and the structure model decide together, section by section. The model listens when a track's stems are ready, when you load it on a deck or make a show for it — never for the whole library at once.",
                                   ja: "Summit の解析と構造モデルがセクションごとに一緒に判断します。モデルは、曲のステムが準備済みのとき、デッキにロードしたとき、ショーを作るときに解析します。ライブラリ全体を一度に処理することはありません。"))
                        FlatButton(L("secfuse.analysis", en: "Analysis", ja: "解析"), active: st.algo == "analysis", compact: true) { set("analysis") }
                            .tip(L("secfuse.analysisTip", en: "Summit's own signal analysis only. Fast, no stems or model needed.", ja: "Summit 独自の信号解析のみ。高速で、ステムもモデルも不要です。"))
                        FlatButton(L("secfuse.model", en: "Model", ja: "モデル"), active: st.algo == "model", compact: true) { set("model") }
                            .tip(L("secfuse.modelTip", en: "The structure model decides (verse, chorus, bridge…); the analysis only fills in where the model cannot run.", ja: "構造モデルが判断します（ヴァース、コーラス、ブリッジ…）。モデルが使えない場合のみ解析で補います。"))
                        FlatButton(L("secfuse.reveal", en: "Folder", ja: "フォルダー"), compact: true) {
                            NSWorkspace.shared.open(BeatlabTrackerText.existingFolder(URL(fileURLWithPath: st.modelPath)))
                        }
                        .tip(L("secfuse.revealTip", en: "Show the model's folder: {p}", ja: "モデルのフォルダーを表示: {p}", ["p": st.modelPath]))
                    }
                }
                if let note = SecfuseSectionsText.note(st) { SyncNote(text: note, kind: .warn).padding(.bottom, Tokens.s2) }
            }
        }
        .task {
            while !Task.isCancelled {
                let next = try? core?.sectionModel()
                if next != st { st = next }
                try? await Task.sleep(for: .seconds(3))
            }
        }
    }

    private func set(_ algo: String) {
        if let next = try? core?.setSections(algo: algo) { st = next }
    }
}

@MainActor
enum SecfuseSectionsText {
    /// The one line that always shows: what decides the sections now, and what the model is doing.
    static func line(_ st: SectionModelStatus) -> String {
        var s: String
        switch (st.algo, st.usesModel) {
        case ("analysis", _):
            s = L("secfuse.lineAnalysis", en: "Summit analysis only", ja: "Summit 解析のみ")
        case ("model", true):
            s = L("secfuse.lineModel", en: "Structure model decides (All-In-One, {n} of 8 folds)", ja: "構造モデルが判断（All-In-One、8 フォールド中 {n}）", ["n": String(st.folds)])
        case (_, true):
            s = L("secfuse.lineAuto", en: "Analysis + structure model (All-In-One, {n} of 8 folds), fused per section", ja: "解析＋構造モデル（All-In-One、8 フォールド中 {n}）をセクションごとに統合", ["n": String(st.folds)])
        default:
            s = L("secfuse.lineFallback", en: "Summit analysis — the structure model cannot run yet", ja: "Summit 解析 — 構造モデルはまだ使えません")
        }
        guard st.usesModel else { return s }
        if let a = st.withModel, let b = st.withoutModel, a + b > 0 {
            s += " · " + L("secfuse.counts", en: "{a} tracks with the model, {b} get it when loaded", ja: "モデル適用 {a} 曲、ロード時に適用 {b} 曲", ["a": String(a), "b": String(b)])
        }
        if st.running {
            s += " · " + L("secfuse.running", en: "listening to a loaded track…", ja: "ロードした曲を解析中…")
        } else if st.held {
            s += " · " + L("secfuse.held", en: "{n} waiting, held while a deck plays", ja: "{n} 曲待機中（デッキ再生中は保留）", ["n": String(max(1, st.waiting))])
        } else if st.waiting > 0 {
            s += " · " + L("secfuse.waiting", en: "{n} waiting", ja: "{n} 曲待機中", ["n": String(st.waiting)])
        }
        return s
    }

    /// What is wrong when the model is wanted but cannot run, or its last failure; nil otherwise.
    static func note(_ st: SectionModelStatus) -> String? {
        guard st.algo != "analysis" else { return nil }
        if !st.modelPresent {
            return L("secfuse.missing", en: "The model's files are not in {p}. Make them once with perform/ml/tools/sections/export_allin1.py; until then sections come from Summit's analysis.",
                     ja: "モデルのファイルが {p} にありません。perform/ml/tools/sections/export_allin1.py で一度作成してください。それまでは Summit 解析のセクションになります。", ["p": st.modelPath])
        }
        if let e = st.lastError {
            return L("secfuse.failed", en: "Last track fell back to Summit's analysis: {e}. It is tried again the next time the track is loaded.",
                     ja: "直近の曲は Summit 解析にフォールバックしました：{e}。次に曲をロードしたとき再試行します。", ["e": e])
        }
        if !st.stemsReady {
            return L("secfuse.noStems", en: "The stem separator's model is not downloaded yet, so the structure model only runs on tracks with prepared stems. Prepare stems for one track in Perform to download it.",
                     ja: "ステム分離のモデルがまだダウンロードされていないため、構造モデルはステム準備済みの曲でのみ動作します。Perform で 1 曲のステムを準備するとダウンロードされます。")
        }
        return nil
    }
}

/// [fuse] "decided by the model (84%)" in a section's why text → a short tag ("Model 84%") and the full text.
@MainActor
enum SecfuseWhy {
    struct Tag: Equatable { var method: String; var percent: Int }

    /// The method ("analysis" | "model" | "both" | "stems") and confidence the analysis wrote into the text.
    nonisolated static func parse(_ text: String?) -> Tag? {
        guard let text, let r = text.range(of: "decided by ") else { return nil }
        let rest = text[r.upperBound...]
        guard let open = rest.range(of: " ("), let pct = rest[open.upperBound...].range(of: "%)") else { return nil }
        let method: String
        switch String(rest[..<open.lowerBound]) {
        case "the analysis": method = "analysis"
        case "the model": method = "model"
        case "the analysis and the model": method = "both"
        case "the stems": method = "stems"
        default: return nil
        }
        guard let p = Int(rest[open.upperBound..<pct.lowerBound]) else { return nil }
        return Tag(method: method, percent: p)
    }

    static func name(_ method: String) -> String {
        switch method {
        case "model": return L("secfuse.by.model", en: "Model", ja: "モデル")
        case "both": return L("secfuse.by.both", en: "Analysis + model", ja: "解析＋モデル")
        case "stems": return L("secfuse.by.stems", en: "Stems", ja: "ステム")
        default: return L("secfuse.by.analysis", en: "Analysis", ja: "解析")
        }
    }

    static func short(_ t: Tag) -> String { "\(name(t.method)) \(t.percent)%" }

    static func sentence(_ t: Tag) -> String {
        L("secfuse.by.sentence", en: "Decided by: {m}, {p}% sure", ja: "判定：{m}（確信度 {p}%）", ["m": name(t.method), "p": String(t.percent)])
    }

    /// The track-level line for a tooltip: whether the structure model listened, or why not yet.
    static func track(_ r: SectionWhyReport?) -> String? {
        guard let r else { return nil }
        if r.modelUsed {
            return L("secfuse.track.model", en: "Sections: analysis + structure model ({s}), {f} form", ja: "セクション：解析＋構造モデル（{s}）、{f}形式",
                     ["s": stems(r.stemsSource), "f": form(r.form)])
        }
        if r.modelPending == true {
            return L("secfuse.track.pending", en: "Sections: analysis only so far ({f} form). The structure model listens when the track is loaded on a deck or a show is made for it.",
                     ja: "セクション：現在は解析のみ（{f}形式）。デッキにロードするかショーを作ると、構造モデルが解析します。", ["f": form(r.form)])
        }
        let why = (r.modelNote?.isEmpty == false) ? " — " + (r.modelNote ?? "") : ""
        return L("secfuse.track.analysis", en: "Sections: analysis only ({f} form)", ja: "セクション：解析のみ（{f}形式）", ["f": form(r.form)]) + why
    }

    private static func form(_ f: String) -> String {
        f == "club" ? L("secfuse.form.club", en: "club", ja: "クラブ") : L("secfuse.form.song", en: "song", ja: "ソング")
    }

    private static func stems(_ s: String?) -> String {
        s == "prepared stems" ? L("secfuse.stems.prepared", en: "prepared stems", ja: "準備済みステム") : L("secfuse.stems.separated", en: "stems separated for this analysis", ja: "この解析用に分離したステム")
    }
}

/// [fuse] A track loaded on a deck asks the core for its structure-model pass (`sections.ensure`): the core runs
/// it one track at a time and holds it while a deck plays (the same pause PerformBackgroundHold sends), so it
/// never competes with the audio. Off the main thread; a no-op when the track already has the model's sections,
/// the choice is Analysis, or the model is not installed.
@MainActor
enum SecfuseDeckLoad {
    static func loaded(_ id: String) {
        guard let core = LiveMode.shared.core?.core else { return }
        Task.detached(priority: .utility) { core.ensureSections(uid: id) }
    }
}

/// [fuse] The tooltip of a section in the Grid & Cue editor.
@MainActor
enum SecfuseSectionHelp {
    static func text(_ s: GESegment, track: SectionWhyReport?) -> String {
        var lines: [String] = [GES.section(s.kind)]
        if let t = SecfuseWhy.parse(s.label) { lines.append(SecfuseWhy.sentence(t)) }
        if let l = s.label, !l.isEmpty {
            // "decided by … · v3 verse · dsp4 chorus · model chorus · <what was heard>": the votes, then the rest
            let parts = l.components(separatedBy: " · ")
            let votes = parts.filter { $0.hasPrefix("v3 ") || $0.hasPrefix("dsp4 ") || $0.hasPrefix("model ") }
            if !votes.isEmpty {
                lines.append(L("secfuse.votes", en: "Votes: {v}", ja: "投票：{v}", ["v": votes.joined(separator: " · ")]))
            }
            let rest = parts.filter { !$0.hasPrefix("decided by ") && !votes.contains($0) }
            if !rest.isEmpty { lines.append(rest.joined(separator: " · ")) }
        }
        if let t = SecfuseWhy.track(track) { lines.append(t) }
        return lines.joined(separator: "\n")
    }
}
