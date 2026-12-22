import AppKit
import PerformEngine
import SummitCoreKit
import SummitUI
import SwiftUI

/// [beatlab] Settings › Library database › "Beat grids": which tracker analyses beat grids in this launch.
/// The Summit Beat Tracker needs its neural model file; without it the basic tracker runs, and this row says so
/// (with the path the file is expected at) instead of falling back silently.
struct BeatlabTrackerRow: View {
    let core: SummitCore?
    @State private var st: BeatTrackerStatus?
    @State private var details = false

    var body: some View {
        // A stack, not a Group: it exists before the first answer, so its task runs.
        VStack(alignment: .leading, spacing: 0) {
            if let st {
                SyncOption(L("beatlab.title", en: "Beat grids"), subtitle: BeatlabTrackerText.plain(st)) {
                    HStack(spacing: Tokens.s2) {
                        SyncLED(on: st.isSBT && st.modelPresent)
                        FlatButton(L("core.why", en: "Details"), active: details, compact: true) { details.toggle() }
                    }
                }
                if details {
                    HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                        Text(BeatlabTrackerText.line(st)).font(Typo.small).foregroundStyle(Tokens.muted)
                        Spacer()
                        FlatButton(L("beatlab.reveal", en: "Show model folder"), compact: true) {
                            let f = URL(fileURLWithPath: st.modelPath)
                            if st.modelPresent { NSWorkspace.shared.activateFileViewerSelecting([f]) }
                            else { NSWorkspace.shared.open(BeatlabTrackerText.existingFolder(f.deletingLastPathComponent())) }
                        }
                        .tip(st.modelPath).fixedSize()
                    }
                    .padding(.leading, Tokens.s3).padding(.bottom, Tokens.s3)
                }
                if let note = BeatlabTrackerText.note(st) { SyncNote(text: note, kind: .warn).padding(.bottom, Tokens.s2) }
            }
        }
        .screenTask {   // [swshell] only while Settings is shown: it is kept alive, a plain .task went on behind every screen
            while !Task.isCancelled {
                let next = await Task.detached(priority: .utility) { [core] in try? core?.beatTracker() }.value   // off main
                SettingsPolls.hit("beatTracker")
                if next != st { st = next }
                try? await Task.sleep(for: .seconds(3))
            }
        }
    }
}

@MainActor
enum BeatlabTrackerText {
    /// [swshell] The row in plain words; `line` (the tracker's name) is behind Details.
    static func plain(_ st: BeatTrackerStatus) -> String {
        st.isSBT ? L("beatlab.plain", en: "Finds every beat, so decks sync and loops land. Running at full accuracy.")
            : L("beatlab.plainBasic", en: "Finds every beat, so decks sync and loops land. Running with less accuracy: a file is missing.")
    }

    /// The one line that always shows: which tracker.
    static func line(_ st: BeatTrackerStatus) -> String {
        st.isSBT
            ? L("beatlab.sbt", en: "Summit Beat Tracker (neural + sample-accurate)")
            : L("beatlab.dsp", en: "Basic tracker — neural model not installed")
    }

    /// What to do about it; nil when the Summit Beat Tracker runs with its model in place.
    static func note(_ st: BeatTrackerStatus) -> String? {
        switch (st.isSBT, st.modelPresent) {
        case (true, true): return nil
        case (false, false):
            return L("beatlab.missing", en: "Summit looks for the model at {p}. Put beat_this_small0.onnx there (perform/ml/tools/export_models.py beat_this makes it), then reopen Summit: tracks analyzed by the basic tracker are analyzed again.", ["p": st.modelPath])
        case (false, true):
            return L("beatlab.restart", en: "The model is installed now ({p}). Reopen Summit to switch to the Summit Beat Tracker; until then new tracks get the basic tracker.", ["p": st.modelPath])
        case (true, false):
            return L("beatlab.gone", en: "The model file is no longer at {p}. Tracks analyzed now fall back to the basic tracker (each grid says so in the grid editor). Put the file back to return to the Summit Beat Tracker.", ["p": st.modelPath])
        }
    }

    /// The folder, or its nearest existing parent (so "Show model folder" always opens something).
    static func existingFolder(_ dir: URL) -> URL {
        var d = dir
        while !FileManager.default.fileExists(atPath: d.path) && d.path != "/" { d = d.deletingLastPathComponent() }
        return d
    }
}
