import SummitKit
import SummitUI
import SwiftUI

/// Top-bar "Analysis tools" button: shows the new-files indicator ("12 new files", "Scanning 12/340", "Library
/// updated: reload") and opens the Tools popover (Library update, Phone streaming, Loudness). PARITY 1.4.
struct ToolsButton: View {
    @Environment(AppModel.self) private var model
    @State private var open = false

    var body: some View {
        let (text, todo) = status
        let running = model.pending?.job.running == true
        Button { open.toggle() } label: {
            HStack(spacing: 6) {
                // Pulses only while a job runs (no endless animation re-rendering the top bar when idle).
                Image(systemName: "chart.bar.xaxis").font(.system(size: 11, weight: .semibold))
                    .symbolEffect(.pulse, options: .repeating, isActive: running)
                // A quiet badge (QA: it was the loudest control on every screen): small text, no outline.
                if let text { Text(text).font(Typo.label(9.5)).textCase(.uppercase).tracking(0.8).lineLimit(1) }
            }
            .foregroundStyle(todo ? Tokens.tube.opacity(0.85) : Tokens.muted)
            .padding(.horizontal, 6).frame(height: 24)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .tip(L("toolsTipWT", en: "Analysis tools: library update, phone copies, loudness", ja: "解析ツール: ライブラリ更新・スマホ用コピー・ラウドネス"))
        .popover(isPresented: $open, arrowEdge: .bottom) { ToolsPopover().environment(model) }
    }

    /// (text, needs attention)
    var status: (String?, Bool) {
        guard let p = model.pending else { return (nil, false) }
        let j = p.job
        if j.running {
            let stage = stageName(j.stage)
            if let d = j.done, let t = j.total { return ("\(stage) \(d)/\(t)", true) }
            return (stage, true)
        }
        if model.updateFinished { return (L("tools.updated", en: "Library updated: reload", ja: "ライブラリ更新済み: 再読み込み"), true) }
        if (p.unanalyzed ?? 0) + (p.unplaced ?? 0) > 0 { return (L("libTodo", ["n": (p.unanalyzed ?? 0) + (p.unplaced ?? 0)]), true) }
        if (p.new ?? 0) > 0 { return (L("libNewFiles", ["n": p.new ?? 0]), true) }
        return (nil, false)
    }
}

struct ToolsPopover: View {
    @Environment(AppModel.self) private var model
    @State private var stream: StreamInfo?
    @State private var loud: Loudness?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Tokens.s4) {
                Text(L("tools.title", en: "Tools", ja: "ツール")).titleStyle(13)
                librarySection
                streamSection
                loudnessSection
                VStack(alignment: .leading, spacing: 6) {
                    SectionHeader("rekordbox")
                    Text(L("tools.rbMoved", en: "Library health, the lock and backups are on the Tagging screen.",
                           ja: "ライブラリの健全性・ロック・バックアップはタグ付け画面にあります。"))
                        .font(Typo.small).foregroundStyle(Tokens.muted)
                    FlatButton(L("mode.tagging"), icon: "arrow.right", compact: true) { model.router.go(.tagging) }
                }
            }
            .padding(Tokens.s4)
        }
        .frame(width: 440, height: 560)
        .background(Tokens.menuBg)
        .task { await refresh() }
        .task(id: model.pending?.job.running) {
            // Faster refresh while something runs.
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(running ? 1.5 : 5))
                await refresh()
            }
        }
    }

    var running: Bool { model.pending?.job.running == true || stream?.job.running == true || loud?.job.running == true }

    func refresh() async {
        await model.pollPending()
        stream = try? await model.api.streamInfo()
        loud = try? await model.api.loudness()
    }

    // MARK: library

    @ViewBuilder var librarySection: some View {
        let p = model.pending
        VStack(alignment: .leading, spacing: 6) {
            SectionHeader(L("library"))
            if let p {
                if p.job.running {
                    ToolsJobProgress(job: p.job) { Task { await model.stopUpdate() } }
                } else {
                    countRow(L("tools.new", en: "New or changed files", ja: "新規・変更ファイル"), p.new)
                    countRow(L("tools.unanalyzed", en: "Scanned, not analyzed", ja: "スキャン済み・未解析"), p.unanalyzed)
                    countRow(L("tools.unplaced", en: "Analyzed, not on the map yet", ja: "解析済み・マップ未配置"), p.unplaced)
                    if (p.failed ?? 0) > 0 { countRow(L("tools.failed", en: "Couldn't be read", ja: "読めなかったファイル"), p.failed, danger: true) }
                    HStack {
                        FlatButton(L("tools.update", en: "Update library ({n})", ja: "ライブラリを更新 ({n})", ["n": p.todo]), kind: p.todo > 0 ? .primary : .outline, compact: true) {
                            Task { await model.startUpdate() }
                        }
                        .disabled(p.todo == 0)
                        FlatButton(L("tools.check", en: "Check again", ja: "再確認"), compact: true) { Task { await model.pollPending() } }
                        if model.updateFinished {
                            FlatButton(L("tools.reload", en: "Reload", ja: "再読み込み"), icon: "arrow.clockwise", compact: true) {
                                Task { await model.reload(); model.updateFinished = false }
                            }
                        }
                    }
                    if let code = p.job.code, code != 0, model.updateFinished || p.job.stopped {
                        Text(p.job.stopped ? L("tools.stopped", en: "Stopped.", ja: "停止しました。") : L("tools.failedRun", en: "The update failed (exit {c}).", ja: "更新に失敗しました ({c})。", ["c": code]))
                            .font(Typo.small).foregroundStyle(Tokens.danger)
                        ToolsLogTail(lines: p.job.log)
                    }
                }
            } else {
                ProgressView().controlSize(.small)
            }
        }
    }

    // MARK: phone streaming

    @ViewBuilder var streamSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            SectionHeader(L("tools.stream", en: "Phone streaming", ja: "スマホ再生")) 
            if let s = stream {
                ForEach(["high", "low"], id: \.self) { q in
                    if let c = s.coverage[q] {
                        HStack {
                            Text(q == "high" ? L("tools.high", en: "High (256k)", ja: "高音質 (256k)") : L("tools.low", en: "Data saver (128k)", ja: "データ節約 (128k)"))
                                .font(Typo.small).foregroundStyle(Tokens.muted)
                            Spacer()
                            Text("\(c.ready) / \(c.total)  \(c.total > 0 ? c.ready * 100 / c.total : 0)%").font(Typo.mono(11))
                        }
                    }
                }
                if s.job.running {
                    ToolsJobProgress(job: s.job) { Task { _ = try? await model.api.stopStreamCopies(); await refresh() } }
                } else {
                    let missing = s.coverage.values.map { $0.total - $0.ready }.max() ?? 0
                    FlatButton(L("tools.copies", en: "Make copies ({n})", ja: "コピーを作成 ({n})", ["n": missing]), compact: true) {
                        Task { _ = try? await model.api.startStreamCopies(); await refresh() }
                    }.disabled(missing == 0)
                }
                if let o = s.offline {
                    Text(L("tools.offline", en: "Offline on the phone: {n} newest tracks, {gb} GB of {b} GB", ja: "スマホのオフライン: 新しい {n} 曲、{gb} / {b} GB",
                           ["n": o.tracks, "gb": String(format: "%.1f", Double(o.bytes) / 1e9), "b": String(format: "%.0f", Double(o.budget_mb) / 1024)]))
                        .font(Typo.small).foregroundStyle(Tokens.muted)
                }
                if let a = s.awake {
                    HStack {
                        Text(L("tools.awake", en: "Keep the Mac awake while serving", ja: "配信中は Mac をスリープさせない")).font(Typo.small).foregroundStyle(Tokens.muted)
                        Spacer()
                        Segmented(selection: Binding(get: { a.keep_awake }, set: { v in Task { _ = try? await model.api.setKeepAwake(v); await refresh() } }),
                                  options: [(false, "Off"), (true, "On")], compact: true)
                    }
                }
                if let peers = s.tailscale?["peers"]?.array, !peers.isEmpty {
                    ForEach(Array(peers.enumerated()), id: \.offset) { _, p in
                        HStack(spacing: 6) {
                            Circle().fill(p["online"]?.bool == true ? Tokens.green : Tokens.faint).frame(width: 6, height: 6)
                            Text(p["name"]?.string ?? "?").font(Typo.small)
                            Spacer()
                            Text(p["online"]?.bool != true ? L("tools.offlinePeer", en: "offline", ja: "オフライン")
                                 : p["direct"]?.bool == true ? L("tools.direct", en: "direct", ja: "直接")
                                 : L("tools.relay", en: "relay via {r}", ja: "{r} 経由", ["r": p["relay"]?.string ?? "?"]))
                                .font(Typo.small).foregroundStyle(Tokens.muted)
                        }
                    }
                }
            } else { ProgressView().controlSize(.small) }
        }
    }

    // MARK: loudness

    @ViewBuilder var loudnessSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            SectionHeader(L("ti.loud"))
            if let l = loud {
                HStack {
                    Text(L("tools.measured", en: "Measured {m} of {t}", ja: "{t} 曲中 {m} 曲を測定", ["m": l.measured, "t": l.total])).font(Typo.small)
                    Spacer()
                    if let m = l.median { Text(String(format: "median %.1f LUFS", m)).font(Typo.mono(11)).foregroundStyle(Tokens.muted) }
                }
                if !l.hist.isEmpty { ToolsHistogram(hist: l.hist.map { [Double($0.bucket), Double($0.n)] }, median: l.median).frame(height: 56) }
                HStack {
                    if l.nQuiet > 0 { outlierButton("quiet", l.nQuiet) }
                    if l.nLoud > 0 { outlierButton("loud", l.nLoud) }
                }
                if l.job.running {
                    ToolsJobProgress(job: l.job) { Task { _ = try? await model.api.stopLoudness(); await refresh() } }
                } else if l.pending > 0 {
                    FlatButton(L("tools.measure", en: "Measure ({n})", ja: "測定 ({n})", ["n": l.pending]), compact: true) {
                        Task { _ = try? await model.api.startLoudness(); await refresh() }
                    }
                }
            } else { ProgressView().controlSize(.small) }
        }
    }

    func outlierButton(_ which: String, _ n: Int) -> some View {
        FlatButton(which == "quiet" ? L("tools.quietPl", en: "Playlist of {n} quiet", ja: "小さい {n} 曲のプレイリスト", ["n": n])
                                    : L("tools.loudPl", en: "Playlist of {n} loud", ja: "大きい {n} 曲のプレイリスト", ["n": n]),
                   icon: "plus", compact: true) {
            Task {
                do {
                    let o = try await model.api.loudnessOutliers(which)
                    await model.newPlaylist(ids: o.ids, name: o.name)
                } catch { model.toasts.error(error) }
            }
        }
    }

    func countRow(_ label: String, _ n: Int?, danger: Bool = false) -> some View {
        HStack {
            Text(label).font(Typo.small).foregroundStyle(Tokens.muted)
            Spacer()
            Text("\(n ?? 0)").font(Typo.mono(11)).foregroundStyle(danger ? Tokens.danger : (n ?? 0) > 0 ? Tokens.tube : Tokens.faint)
        }
    }
}

/// A job's stage, progress bar, Stop and log tail.
struct ToolsJobProgress: View {
    let job: JobState
    let stop: () -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(stageName(job.stage)).font(Typo.label(10.5)).textCase(.uppercase).tracking(1).foregroundStyle(Tokens.tube)
                if let d = job.done, let t = job.total { Text("\(d) / \(t)").font(Typo.mono(11)).foregroundStyle(Tokens.muted) }
                Spacer()
                FlatButton(L("tools.stop", en: "Stop", ja: "停止"), kind: .danger, compact: true, action: stop)
            }
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    Rectangle().fill(Tokens.tint(0.1))
                    Rectangle().fill(Tokens.sign).frame(width: g.size.width * (job.fraction ?? 0))
                }
            }
            .frame(height: 3)
            ToolsLogTail(lines: job.log)
        }
    }
}

struct ToolsLogTail: View {
    let lines: [String]
    var body: some View {
        if !lines.isEmpty {
            Text(lines.suffix(6).joined(separator: "\n")).font(.system(size: 10, design: .monospaced)).foregroundStyle(Tokens.faint)
                .lineLimit(8).textSelection(.enabled)
        }
    }
}

/// Loudness histogram: bars per LUFS bucket, the median's bucket in tube white.
struct ToolsHistogram: View {
    let hist: [[Double]]
    let median: Double?
    var body: some View {
        Canvas { ctx, sz in
            let maxN = hist.map { $0.count > 1 ? $0[1] : 0 }.max() ?? 1
            let w = sz.width / CGFloat(hist.count)
            for (k, b) in hist.enumerated() where b.count > 1 {
                let h = CGFloat(b[1] / max(maxN, 1)) * (sz.height - 12)
                let isMedian = median.map { Int($0.rounded(.down)) == Int(b[0]) } ?? false
                ctx.fill(Path(CGRect(x: CGFloat(k) * w + 1, y: sz.height - 12 - h, width: w - 2, height: h)),
                         with: .color(isMedian ? Tokens.tube : Tokens.sign.opacity(0.8)))
            }
            if let f = hist.first, let l = hist.last {
                ctx.draw(Text("\(Int(f[0]))").font(Typo.mono(9)).foregroundColor(Tokens.faint), at: CGPoint(x: 8, y: sz.height - 4))
                ctx.draw(Text("\(Int(l[0])) LUFS").font(Typo.mono(9)).foregroundColor(Tokens.faint), at: CGPoint(x: sz.width - 26, y: sz.height - 4))
            }
        }
        .help(hist.map { "\(Int($0[0])) LUFS: \(Int($0.count > 1 ? $0[1] : 0))" }.joined(separator: "\n"))
    }
}

/// "scan" → "Scanning" (from i18n `upd.*`), unknown stages capitalised.
@MainActor func stageName(_ stage: String?) -> String {
    guard let stage else { return "…" }
    let key = "upd.\(stage)", s = L(key)
    return s == key ? stage.capitalized : s
}
