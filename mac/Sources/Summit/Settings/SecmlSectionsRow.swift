import AppKit
import PerformEngine
import SummitCoreKit
import SummitUI
import SwiftUI

/// [secml] Settings › Library database › "Sections": which segmenter makes a track's sections (what the
/// lighting follows). The structure model needs its files and the stem separator; when either is missing this
/// row says so and Summit's own analysis runs, never silently.
struct SecmlSectionsRow: View {
    let core: SummitCore?
    @State private var st: SectionModelStatus?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let st {
                SyncOption(L("secml.title", en: "Sections", ja: "セクション"), subtitle: SecmlSectionsText.line(st)) {
                    HStack(spacing: Tokens.s2) {
                        SyncLED(on: st.usesModel)
                        FlatButton(L("secml.dsp", en: "Analysis", ja: "解析"), active: !st.wantsModel, compact: true) { set(false) }
                            .tip(L("secml.dspTip", en: "Sections from Summit's own signal analysis. Fast, no stems needed.", ja: "Summit 独自の信号解析によるセクション。高速で、ステム不要です。"))
                        FlatButton(L("secml.ml", en: "Model", ja: "モデル"), active: st.wantsModel, compact: true) { set(true) }
                            .tip(L("secml.mlTip", en: "Sections from a music structure model that listens to the track's stems (verse, chorus, bridge…). About 10 s more per track.", ja: "曲のステムを聴く音楽構造モデルによるセクション（ヴァース、コーラス、ブリッジ…）。1曲あたり約10秒長くかかります。"))
                        FlatButton(L("secml.reveal", en: "Folder", ja: "フォルダー"), compact: true) {
                            NSWorkspace.shared.open(BeatlabTrackerText.existingFolder(URL(fileURLWithPath: st.modelPath)))
                        }
                        .tip(L("secml.revealTip", en: "Show the model's folder: {p}", ja: "モデルのフォルダーを表示: {p}", ["p": st.modelPath]))
                    }
                }
                if let note = SecmlSectionsText.note(st) { SyncNote(text: note, kind: .warn).padding(.bottom, Tokens.s2) }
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

    private func set(_ on: Bool) {
        if let next = try? core?.setSectionModel(on: on) { st = next }
    }
}

@MainActor
enum SecmlSectionsText {
    /// The one line that always shows: what a track analysed now gets.
    static func line(_ st: SectionModelStatus) -> String {
        if st.usesModel {
            return L("secml.lineMl", en: "Structure model (All-In-One, {n} of 8 folds) on the track's stems. Applies to tracks analysed from now on.",
                     ja: "構造モデル（All-In-One、8 フォールド中 {n}）が曲のステムを解析します。これから解析する曲に適用されます。", ["n": String(st.folds)])
        }
        return st.wantsModel
            ? L("secml.lineFallback", en: "Summit analysis — the structure model cannot run yet", ja: "Summit 解析 — 構造モデルはまだ使えません")
            : L("secml.lineDsp", en: "Summit analysis", ja: "Summit 解析")
    }

    /// What to do when the model is chosen but cannot run; nil otherwise.
    static func note(_ st: SectionModelStatus) -> String? {
        guard st.wantsModel, !st.usesModel else { return nil }
        if !st.modelPresent {
            return L("secml.missing", en: "The model's files are not in {p}. Make them once with perform/ml/tools/sections/export_allin1.py; until then sections come from Summit's analysis.",
                     ja: "モデルのファイルが {p} にありません。perform/ml/tools/sections/export_allin1.py で一度作成してください。それまでは Summit 解析のセクションになります。", ["p": st.modelPath])
        }
        return L("secml.noStems", en: "The stem separator's model is not downloaded yet. Prepare stems for one track in Perform; until then sections come from Summit's analysis.",
                 ja: "ステム分離のモデルがまだダウンロードされていません。Perform で 1 曲のステムを準備してください。それまでは Summit 解析のセクションになります。")
    }
}
