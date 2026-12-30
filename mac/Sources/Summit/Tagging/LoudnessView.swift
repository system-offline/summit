import SummitKit
import SummitUI
import SwiftUI

/// Loudness (EBU R128, measured by ffmpeg from the files, which are only read): coverage, the library's median,
/// a histogram, the quiet / loud outliers with the trim each needs, and why (the arithmetic) for any of them.
struct LoudnessView: View {
    @Bindable var m: TaggingModel
    @Environment(ToastCenter.self) private var toasts
    @Environment(PlaylistStore.self) private var playlists
    @Environment(PlayerStore.self) private var player
    @Environment(LibraryStore.self) private var library
    @Environment(Router.self) private var router
    @Environment(AppModel.self) private var app
    @State private var openQuiet = true
    @State private var openLoud = true
    @State private var tagFilter = TrackFilter()

    var body: some View {
        content.onChange(of: m.loud?.quiet.first?.id) { _, first in
            // SUMMIT_TAGGING_OPEN=1 (snapshots): show the why pane filled in
            if ProcessInfo.processInfo.environment["SUMMIT_TAGGING_OPEN"] == "1", m.loudPick == nil { m.loudPick = m.loud?.quiet.first }
            _ = first
        }
    }

    private var content: some View {
        GeometryReader { g in
            let wide = g.size.width >= 980
            if let l = m.loud {
                if wide {
                    HStack(alignment: .top, spacing: 0) {
                        ScrollView { left(l).padding(Tokens.s6) }.frame(width: (g.size.width * 0.45).rounded())
                        Hairline(.vertical)
                        VStack(spacing: 0) {
                            ScrollView { lists(l).padding(.horizontal, Tokens.s6).padding(.top, Tokens.s4) }
                            Hairline()
                            why(l).padding(.horizontal, Tokens.s6).padding(.vertical, Tokens.s3)
                        }
                    }
                } else {
                    ScrollView {
                        VStack(alignment: .leading, spacing: Tokens.s4) {
                            left(l)
                            Hairline()
                            lists(l)
                            Hairline()
                            why(l)
                        }
                        .padding(Tokens.s6)
                    }
                }
            } else if let e = m.loudError {
                EmptyState(L("part.loud"), symbol: "exclamationmark.triangle", message: e, actionTitle: TG.checkAgain) {
                    Task { await m.loadLoudness() }
                }
            } else {
                FlatBar(value: 0, height: 3, indeterminate: true).frame(width: 320).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }

    // MARK: left: numbers, job, histogram

    private func left(_ l: Loudness) -> some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            HStack(alignment: .firstTextBaseline) {
                Text(L("ld.measured")).font(Typo.body(12.5)).foregroundStyle(Tokens.muted)
                Spacer()
                Text("\(l.measured.grouped) / \(l.total.grouped)").font(Typo.mono(13)).foregroundStyle(Tokens.text)
                if l.failed > 0 {
                    Text("· " + L("ld.failedN", ["n": l.failed.grouped])).font(Typo.mono(12)).foregroundStyle(Tokens.danger)
                        .help(L("tagging.failedTip", en: "ffmpeg couldn't read these files; they're tried again after they change"))
                }
            }
            FlatBar(value: frac(l.measured, l.total), color: Tokens.green, height: 3)
            HStack(alignment: .firstTextBaseline) {
                Text(L("ld.median")).font(Typo.body(12.5)).foregroundStyle(Tokens.muted)
                Spacer()
                Text(l.median.map { String(format: "%.1f LUFS", $0) } ?? "—").font(Typo.body(22, .semibold)).foregroundStyle(TagColor.warn)
                    .monospacedDigit()
            }
            job(l)
            Hairline(color: Tokens.lineSoft)
            if l.hist.isEmpty {
                Hint(text: TG.loudEmpty, color: Tokens.muted).padding(.vertical, Tokens.s3)
            } else {
                Histogram(hist: l.hist, median: l.median).frame(height: 150)
                    .help(L("ld.histTip"))
            }
            Hint(text: L("ld.hint")).padding(.top, Tokens.s2)
        }
    }

    @ViewBuilder private func job(_ l: Loudness) -> some View {
        let j = l.job
        VStack(alignment: .leading, spacing: Tokens.s2) {
            if j.running {
                HStack(spacing: Tokens.s3) {
                    Text(TG.measuring).labelStyle(10.5, color: Tokens.tube, tracking: 1.6)
                    if let d = j.done, let t = j.total { Text("\(d.grouped) / \(t.grouped)").font(Typo.mono(12)).foregroundStyle(Tokens.text) }
                    Spacer()
                    FlatButton(L("stop"), icon: "stop.fill", kind: .danger, compact: true) { Task { await m.stopLoudness(toasts: toasts) } }
                        .tip(TG.stopTip).disabled(m.loudBusy)
                }
                if let d = j.done, let t = j.total, t > 0 { FlatBar(value: frac(d, t), height: 5) }
                else { FlatBar(value: 0, height: 5, indeterminate: true) }
                Hint(text: TG.stopTip)
            } else {
                HStack(spacing: Tokens.s3) {
                    if l.pending > 0 {
                        FlatButton(L("ld.run", ["n": l.pending.grouped]), icon: "waveform", kind: .primary) {
                            Task { await m.startLoudness(toasts: toasts) }
                        }
                        .disabled(m.loudBusy)
                        .tip(L("tagging.measureTip", en: "Queues the unmeasured tracks for background analysis; files are only read"))
                    } else {
                        Image(systemName: "checkmark").font(.system(size: 11, weight: .bold)).foregroundStyle(Tokens.green)
                        Text(TG.allMeasured).font(Typo.body(12.5)).foregroundStyle(Tokens.green)
                    }
                    Spacer()
                }
            }
            if let msg = m.loudMessage { InlineMessage(text: msg.text, ok: msg.ok) { m.loudMessage = nil } }
            if !j.running, j.failed || (m.loudMessage?.ok == false), !j.log.isEmpty {
                Text(TG.log).labelStyle(9.5, color: Tokens.muted, tracking: 1.4)
                Text(j.log.joined(separator: "\n")).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted).textSelection(.enabled)
            }
        }
        .padding(.vertical, Tokens.s1)
    }

    // MARK: right: outliers

    private func filtered(_ rows: [LoudRow]) -> [LoudRow] {
        guard tagFilter.isActive else { return rows }
        let keep = Set(app.tags.filter(library.tracks(ids: rows.map(\.id)), tagFilter).map(\.id))
        return rows.filter { keep.contains($0.id) }
    }

    private func lists(_ l: Loudness) -> some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            if l.median == nil {
                EmptyState(L("part.loud"), symbol: "waveform", message: TG.loudEmpty)
            } else {
                let quietRows = filtered(l.quiet)
                let loudRows = filtered(l.loud)
                HStack(spacing: Tokens.s2) {
                    TrackFilterButton(filter: $tagFilter)
                    Spacer()
                }
                if tagFilter.isActive {
                    TrackFilterChips(filter: $tagFilter)
                    Hairline(color: Tokens.lineSoft)
                }
                Disclosure(title: L("ld.quiet", ["n": (tagFilter.isActive ? quietRows.count : l.nQuiet).grouped, "d": String(format: "%g", l.outlierDb)]), open: $openQuiet) {
                    outliers(quietRows, n: tagFilter.isActive ? quietRows.count : l.nQuiet, which: "quiet")
                }
                Disclosure(title: L("ld.loud", ["n": (tagFilter.isActive ? loudRows.count : l.nLoud).grouped, "d": String(format: "%g", l.outlierDb)]), open: $openLoud) {
                    outliers(loudRows, n: tagFilter.isActive ? loudRows.count : l.nLoud, which: "loud")
                }
            }
        }
    }

    @ViewBuilder private func outliers(_ rows: [LoudRow], n: Int, which: String) -> some View {
        if rows.isEmpty {
            Hint(text: L("ld.none"), color: Tokens.muted).padding(.vertical, Tokens.s1)
        } else {
            VStack(alignment: .leading, spacing: 0) {
                HStack {
                    FlatButton(L("ld.makePl", ["n": n.grouped]), icon: "text.badge.plus", compact: true) {
                        Task {
                            if let id = await m.makeOutlierPlaylist(which, playlists: playlists, toasts: toasts) {
                                toasts.show(m.loudMessage?.text ?? "", action: L("tagging.open", en: "Open")) { router.go(.playlists, String(id)) }
                            }
                        }
                    }
                    Spacer()
                    if rows.count < n { Text(L("ld.firstN", ["n": rows.count])).font(Typo.body(11)).foregroundStyle(Tokens.faint) }
                }
                .padding(.vertical, Tokens.s2)
                ForEach(rows) { r in
                    LoudRowView(r: r, picked: m.loudPick?.id == r.id, playing: player.currentID == r.id) {
                        m.loudPick = r
                    } play: {
                        let ids = rows.map(\.id).filter { library.track(id: $0) != nil }
                        player.play(ids: ids, startAt: ids.firstIndex(of: r.id) ?? 0)
                    }
                    .contextMenu {
                        MenuItemsView(items: app.trackMenu([r.id], extra: [.action(TG.whyTitle, symbol: "questionmark.circle") { m.loudPick = r }]))
                    }
                }
            }
        }
    }

    // MARK: why

    @ViewBuilder private func why(_ l: Loudness) -> some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Text(TG.whyTitle).labelStyle(10, color: Tokens.sign, tracking: 1.8)
            if let r = m.loudPick, let med = l.median {
                HStack(alignment: .firstTextBaseline) {
                    (Text(r.title).foregroundStyle(Tokens.hi) + Text(r.artist.isEmpty ? "" : "  ·  \(r.artist)").foregroundStyle(Tokens.muted))
                        .font(Typo.body(13, .medium)).lineLimit(1)
                    Spacer()
                    IconButton("play.fill", size: 11, help: L("play").replacingOccurrences(of: "▶ ", with: "")) { player.play(id: r.id) }
                }
                HStack(spacing: Tokens.s6) {
                    stat(L("ld.integrated"), String(format: "%.1f LUFS", r.lufs))
                    stat(L("ld.peak"), r.peak.map { String(format: "%.1f dBTP", $0) } ?? "—")
                    stat(L("ld.lra"), r.lra.map { String(format: "%.1f LU", $0) } ?? "—")
                }
                Text(TG.whyMath(String(format: "%.1f", med), String(format: "%.1f", r.lufs), signedDb(r.trim)))
                    .font(Typo.mono(11.5)).foregroundStyle(Tokens.text)
                Text(L("ld.trimLine", ["t": signedDb(r.trim), "m": String(format: "%.1f", med)]))
                    .font(Typo.body(12)).foregroundStyle(abs(r.trim) >= l.outlierDb ? TagColor.warn : Tokens.muted)
                Text(r.trim < 0 ? TG.whyDown : r.clips ? L("ld.clipNote") : TG.whyNoClip)
                    .font(Typo.body(12)).foregroundStyle(r.clips ? Tokens.danger : Tokens.muted)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                Hint(text: TG.whyPick, color: Tokens.muted)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func stat(_ k: String, _ v: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(k).font(Typo.body(11)).foregroundStyle(Tokens.muted)
            Text(v).font(Typo.mono(13)).foregroundStyle(Tokens.text)
        }
    }
}

private struct LoudRowView: View {
    var r: LoudRow
    var picked: Bool
    var playing: Bool
    var pick: () -> Void
    var play: () -> Void
    @State private var hover = false
    var body: some View {
        HStack(spacing: Tokens.s2) {
            Image(systemName: playing ? "speaker.wave.2.fill" : "play.fill").font(.system(size: 9))
                .foregroundStyle(playing ? Tokens.sign : hover ? Tokens.tube : .clear).frame(width: 14)
                .onTapGesture(perform: play)
            (Text(r.title).foregroundStyle(picked || playing ? Tokens.hi : Tokens.text)
             + Text(r.artist.isEmpty ? "" : "  ·  \(r.artist)").foregroundStyle(Tokens.muted))
                .font(Typo.body(12.5)).lineLimit(1)
            Spacer(minLength: Tokens.s2)
            Text("\(signedDb(r.trim)) dB").font(Typo.mono(11.5)).foregroundStyle(r.clips ? Tokens.danger : Tokens.tube)
        }
        .padding(.horizontal, Tokens.s1)
        .frame(height: Tokens.rowHeight)
        .background(picked ? Tokens.selection : hover ? Tokens.hover : .clear)
        .overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture(count: 2, perform: play)
        .simultaneousGesture(TapGesture().onEnded(pick))
        .help(String(format: "%.1f LUFS · %@ dBTP", r.lufs, r.peak.map { String(format: "%.1f", $0) } ?? "—")
              + (r.clips ? " · " + L("ld.clipNote") : ""))
    }
}

/// 1-LUFS buckets, the median's bucket in amber, axis labels every 5 LUFS. Each bar has its own tooltip.
private struct Histogram: View {
    var hist: [(bucket: Int, n: Int)]
    var median: Double?
    var body: some View {
        let top = max(1, hist.map(\.n).max() ?? 1)
        let mb = median.map { Int(($0).rounded(.down)) }
        VStack(spacing: 4) {
            HStack(alignment: .bottom, spacing: 2) {
                ForEach(hist, id: \.bucket) { h in
                    let on = h.bucket == mb
                    VStack(spacing: 0) {
                        Spacer(minLength: 0)
                        Rectangle().fill(on ? TagColor.warn : Tokens.sign.opacity(0.75))
                            .frame(height: max(h.n > 0 ? 2 : 0, CGFloat(h.n) / CGFloat(top) * 120))
                            .shadow(color: on ? TagColor.warn.opacity(0.6) : .clear, radius: 4)
                    }
                    .frame(maxWidth: .infinity)
                    .contentShape(Rectangle())
                    .help(TG.histBar(h.bucket, h.n))
                }
            }
            Hairline(color: Tokens.line)
            HStack(spacing: 2) {
                ForEach(hist, id: \.bucket) { h in
                    Text(h.bucket % 5 == 0 ? "\(h.bucket)" : "").font(Typo.mono(9.5)).foregroundStyle(Tokens.faint)
                        .fixedSize().frame(maxWidth: .infinity)
                }
            }
            HStack {
                Text(TG.lufsAxis).font(Typo.body(10.5)).foregroundStyle(Tokens.faint)
                Spacer()
                if let median {
                    Rectangle().fill(TagColor.warn).frame(width: 8, height: 8)
                    Text("\(TG.median) \(String(format: "%.1f", median))").font(Typo.body(10.5)).foregroundStyle(Tokens.muted)
                }
            }
        }
    }
}
