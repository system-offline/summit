import SummitKit
import SummitUI
import SwiftUI

/// Track info (PARITY 1.10, working tree): title, artist, album · year · format, the file, and loudness from
/// `GET /api/track/info?i=`. Esc / × / click outside closes.
struct TrackInfoSheet: View {
    let index: Int
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var info: TrackInfo?
    @State private var error: String?
    @State private var practiceMode = PracticeMode.shared.enabled

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let t = model.library.track(at: index)
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .top, spacing: Tokens.s3) {
                Art(id: t?.id, size: 64)
                VStack(alignment: .leading, spacing: 3) {
                    Text(t?.title ?? "—").font(Typo.body(16, .semibold)).foregroundStyle(Tokens.hi).textSelection(.enabled)
                    Text(t?.artist ?? "").font(Typo.body(13)).foregroundStyle(Tokens.text).textSelection(.enabled)
                    Text(meta(t)).font(Typo.small).foregroundStyle(Tokens.muted)
                }
                Spacer()
                IconButton("xmark", size: 11, help: "Close  (Esc)") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            .padding(Tokens.s4)
            Hairline()
            ScrollView {
                VStack(alignment: .leading, spacing: Tokens.s2) {
                    if let t {
                        row("BPM", practiceMode ? PracticeMode.placeholder : (t.bpm.map(String.init) ?? "—"))
                        row(L("ti.key", en: "Key"), t.key ?? "—")
                        row(L("ti.time", en: "Time"), t.durationText)
                        row(L("ti.added", en: "Added"), t.added > 0 ? Date(timeIntervalSince1970: Double(t.added)).formatted(date: .abbreviated, time: .omitted) : "—")
                    }
                    if let f = info?.track.file {
                        row(L("ti.file", en: "File"), f, mono: true)
                        HStack {
                            Spacer().frame(width: 104)
                            FlatButton(L("ti.reveal", en: "Show in Finder"), icon: "folder", compact: true) {
                                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: f)])
                            }
                        }
                    }
                    SectionHeader(L("ti.loud")).padding(.top, Tokens.s3)
                    loudness
                    if let error { Text(error).font(Typo.small).foregroundStyle(Tokens.danger) }
                }
                .padding(Tokens.s4)
            }
        }
        .frame(width: 600, height: 460)
        .background(Tokens.menuBg)
        .task(id: index) {
            do { info = try await model.api.trackInfo(index: index) } catch { self.error = error.summitMessage }
        }
        .onReceive(NotificationCenter.default.publisher(for: PracticeMode.changedNotification)) { _ in
            practiceMode = PracticeMode.shared.enabled
        }
    }

    func meta(_ t: Track?) -> String {
        var parts: [String] = []
        if let a = info?.track.album ?? t?.album, !a.isEmpty { parts.append(a) }
        if let y = info?.track.year { parts.append(String(y)) }
        if let f = info?.track.format ?? t?.ext { parts.append(f.uppercased()) }
        return parts.joined(separator: " · ")
    }

    @ViewBuilder var loudness: some View {
        if let l = info?.loudness, let o = l.object, !l.isNull {
            if let err = o["error"]?.string { Text(err).font(Typo.small).foregroundStyle(Tokens.danger) }
            if let lufs = o["lufs"]?.double {
                row(L("ti.lufs", en: "Integrated"), String(format: "%.1f LUFS", lufs))
                if let p = o["peak"]?.double { row(L("ti.peak", en: "True peak"), String(format: "%.1f dBTP", p)) }
                if let r = o["lra"]?.double { row(L("ti.lra", en: "Range"), String(format: "%.1f LU", r)) }
                if let trim = o["trim"]?.double {
                    let ref = o["median"]?.double
                    Text(L("ti.trim", en: "Trim {t} dB to match your library's typical {m} LUFS",
                           ["t": String(format: "%+.1f", trim), "m": ref.map { String(format: "%.1f", $0) } ?? "—"]))
                        .font(Typo.small).foregroundStyle(abs(trim) >= 3 ? Tokens.danger : Tokens.muted)
                }
                if let trim = o["trim"]?.double, let p = o["peak"]?.double, p + trim > 0 {
                    Text(L("ti.clips", en: "Clips at that gain: a limiter would be needed."))
                        .font(Typo.small).foregroundStyle(Tokens.danger)
                }
            }
        } else if info != nil {
            Text(L("ti.notMeasured")).font(Typo.small).foregroundStyle(Tokens.muted)
        } else {
            ProgressView().controlSize(.small)
        }
    }

    func row(_ k: String, _ v: String, mono: Bool = false) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
            Text(k).font(Typo.small).foregroundStyle(Tokens.muted).frame(width: 92, alignment: .leading)
            Text(v).font(mono ? .system(size: 11, design: .monospaced) : Typo.body(12.5)).foregroundStyle(Tokens.text)
                .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
        }
    }
}
