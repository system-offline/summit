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
    @State private var details = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let st {
                SyncOption(L("secfuse.title2", en: "Song sections"), subtitle: SecfuseSectionsText.plain(st)) {
                    HStack(spacing: Tokens.s2) {
                        SyncLED(on: st.usesModel || st.algo == "analysis", busy: st.running)
                        FlatButton(L("secfuse.auto2", en: "Best"), active: st.algo == "auto", compact: true) { set("auto") }
                            .tip(L("secfuse.auto2Tip", en: "Recommended. Summit measures the song and also listens to it, and uses the better answer for each part. It listens the first time you load a track or make its light show."))
                        FlatButton(L("secfuse.analysis2", en: "Quick"), active: st.algo == "analysis", compact: true) { set("analysis") }
                            .tip(L("secfuse.analysis2Tip", en: "Only measures the song. Fastest, and good for club tracks with clear drops."))
                        FlatButton(L("secfuse.model2", en: "Listening"), active: st.algo == "model", compact: true) { set("model") }
                            .tip(L("secfuse.model2Tip", en: "Goes by listening alone. Can be better for songs with verses and choruses."))
                        FlatButton(L("core.why", en: "Details"), active: details, compact: true) { details.toggle() }
                    }
                }
                if details {
                    HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                        Text(SecfuseSectionsText.line(st)).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                        Spacer()
                        FlatButton(L("beatlab.reveal", en: "Show model folder"), compact: true) {
                            NSWorkspace.shared.open(BeatlabTrackerText.existingFolder(URL(fileURLWithPath: st.modelPath)))
                        }
                        .tip(st.modelPath).fixedSize()
                    }
                    .padding(.leading, Tokens.s3).padding(.bottom, Tokens.s3)
                }
                if let note = SecfuseSectionsText.note(st) { SyncNote(text: note, kind: .warn).padding(.bottom, Tokens.s2) }
            }
        }
        .screenTask {   // [swshell] only while Settings is shown: it is kept alive, a plain .task went on behind every screen
            while !Task.isCancelled {
                let next = await Task.detached(priority: .utility) { [core] in try? core?.sectionModel() }.value   // off main
                SettingsPolls.hit("sectionModel")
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
    /// [swshell] The row in plain words; `line` below is behind Details.
    static func plain(_ st: SectionModelStatus) -> String {
        var s = L("secfuse.plain", en: "Finds the verses, builds and drops in each song. The lights follow them.")
        if st.running { s += " " + L("secfuse.plainRun", en: "Listening to a track now.") }
        else if st.waiting > 0 { s += " " + L("secfuse.plainWait", en: "{n} tracks to listen to.", ["n": st.waiting]) + (st.held ? " " + L("secfuse.plainHeld", en: "Waiting until the decks stop.") : "") }
        return s
    }

    /// The one line that always shows: what decides the sections now, and what the model is doing.
    static func line(_ st: SectionModelStatus) -> String {
        var s: String
        switch (st.algo, st.usesModel) {
        case ("analysis", _):
            s = L("secfuse.lineAnalysis", en: "Summit analysis only")
        case ("model", true):
            s = L("secfuse.lineModel", en: "Structure model decides (All-In-One, {n} of 8 folds)", ["n": String(st.folds)])
        case (_, true):
            s = L("secfuse.lineAuto", en: "Analysis + structure model (All-In-One, {n} of 8 folds), fused per section", ["n": String(st.folds)])
        default:
            s = L("secfuse.lineFallback", en: "Summit analysis — the structure model cannot run yet")
        }
        guard st.usesModel else { return s }
        if let a = st.withModel, let b = st.withoutModel, a + b > 0 {
            s += " · " + L("secfuse.counts", en: "{a} tracks with the model, {b} get it when loaded", ["a": String(a), "b": String(b)])
        }
        if st.running {
            s += " · " + L("secfuse.running", en: "listening to a loaded track…")
        } else if st.held {
            s += " · " + L("secfuse.held", en: "{n} waiting, held while a deck plays", ["n": String(max(1, st.waiting))])
        } else if st.waiting > 0 {
            s += " · " + L("secfuse.waiting", en: "{n} waiting", ["n": String(st.waiting)])
        }
        return s
    }

    /// What is wrong when the model is wanted but cannot run, or its last failure; nil otherwise.
    static func note(_ st: SectionModelStatus) -> String? {
        guard st.algo != "analysis" else { return nil }
        if !st.modelPresent {
            return L("secfuse.missing", en: "The model's files are not in {p}. Make them once with perform/ml/tools/sections/export_allin1.py; until then sections come from Summit's analysis.", ["p": st.modelPath])
        }
        if let e = st.lastError {
            return L("secfuse.failed", en: "Last track fell back to Summit's analysis: {e}. It is tried again the next time the track is loaded.", ["e": e])
        }
        if !st.stemsReady {
            return L("secfuse.noStems", en: "The stem separator's model is not downloaded yet, so the structure model only runs on tracks with prepared stems. Prepare stems for one track in Perform to download it.")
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
        case "model": return L("secfuse.by.model", en: "Model")
        case "both": return L("secfuse.by.both", en: "Analysis + model")
        case "stems": return L("secfuse.by.stems", en: "Stems")
        default: return L("secfuse.by.analysis", en: "Analysis")
        }
    }

    static func short(_ t: Tag) -> String { "\(name(t.method)) \(t.percent)%" }

    static func sentence(_ t: Tag) -> String {
        L("secfuse.by.sentence", en: "Decided by: {m}, {p}% sure", ["m": name(t.method), "p": String(t.percent)])
    }

    /// The track-level line for a tooltip: whether the structure model listened, or why not yet.
    static func track(_ r: SectionWhyReport?) -> String? {
        guard let r else { return nil }
        if r.modelUsed {
            return L("secfuse.track.model", en: "Sections: analysis + structure model ({s}), {f} form",
                     ["s": stems(r.stemsSource), "f": form(r.form)])
        }
        if r.modelPending == true {
            return L("secfuse.track.pending", en: "Sections: analysis only so far ({f} form). The structure model listens when the track is loaded on a deck or a show is made for it.", ["f": form(r.form)])
        }
        let why = (r.modelNote?.isEmpty == false) ? " — " + (r.modelNote ?? "") : ""
        return L("secfuse.track.analysis", en: "Sections: analysis only ({f} form)", ["f": form(r.form)]) + why
    }

    private static func form(_ f: String) -> String {
        f == "club" ? L("secfuse.form.club", en: "club") : L("secfuse.form.song", en: "song")
    }

    private static func stems(_ s: String?) -> String {
        s == "prepared stems" ? L("secfuse.stems.prepared", en: "prepared stems")
            : s == "kept from an earlier listen" ? L("secfuse.stems.kept", en: "remembered from an earlier listen")   // [songform2]
            : L("secfuse.stems.separated", en: "stems separated for this analysis")
    }
}

/// [fuse] A track loaded on a deck asks the core for its structure-model pass (`sections.ensure`): the core runs
/// it one track at a time and holds it while a deck plays (the same pause PerformBackgroundHold sends), so it
/// never competes with the audio. Off the main thread; a no-op when the track already has the model's sections,
/// the choice is Analysis, or the model is not installed.
@MainActor
enum SecfuseDeckLoad {
    static func loaded(_ id: String) {
        // Never run HTDemucs + section model inference while Live Mode or playback is active (ADR-0014).
        guard !LiveActivityGate.shared.isActive, let core = LiveMode.shared.core?.core else { return }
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
                lines.append(L("secfuse.votes", en: "Votes: {v}", ["v": votes.joined(separator: " · ")]))
            }
            let rest = parts.filter { !$0.hasPrefix("decided by ") && !votes.contains($0) }
            if !rest.isEmpty { lines.append(rest.joined(separator: " · ")) }
        }
        if let t = SecfuseWhy.track(track) { lines.append(t) }
        return lines.joined(separator: "\n")
    }
}
