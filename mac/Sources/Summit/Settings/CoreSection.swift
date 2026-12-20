import AppKit
import PerformEngine
import SummitCoreKit
import SummitKit
import SummitUI
import SwiftUI

/// Settings › Library database: Summit's own database (perform/core). Where it is, what the first-run import
/// brought across, the watched music folder (read only) and its scans, background analysis (progress, pause, and
/// why a track isn't analysed), and daily backups.
struct CoreSection: View {
    @Environment(AppModel.self) private var app
    @State private var showImport = false
    @State private var showWhy = false

    var body: some View {
        let core = app.core
        VStack(alignment: .leading, spacing: 0) {
            SyncHead(L("core.title", en: "Library database", ja: "ライブラリ データベース"))
            switch core.phase {
            case .off:
                SyncNote(text: L("core.off", en: "No library database in this window.", ja: "このウィンドウにはライブラリ データベースがありません。"))
            case .failed(let m):
                SyncNote(text: L("core.failedNote", en: "Didn't open: {m}. Your library can't be shown until this is fixed; the daily copies in backups/core can be put back in its place.", ja: "開けませんでした: {m}。直るまでライブラリは表示できません。backups/core にある毎日のコピーで置き換えられます。", ["m": m]), kind: .error)
            case .importing, .opening:
                HStack { ProgressView().controlSize(.small); Text(app.coreLoadingText ?? "").font(Typo.small).foregroundStyle(Tokens.muted) }
            case .ready:
                ready(core)
            }
        }
        .task {
            await app.core.refresh()
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                await app.core.refresh(light: !(showWhy || showImport))
            }
        }
    }

    @ViewBuilder func ready(_ core: CoreModel) -> some View {
        let r = core.report
        Text(L("core.sub", en: "Summit keeps your library, playlists, likes, cues and analysis in its own database. The old summit.db is left as it was (a fallback); music files are only read.",
               ja: "ライブラリ・プレイリスト・お気に入り・キュー・解析は Summit 独自のデータベースに保存されます。旧 summit.db はそのまま残り、音楽ファイルは読み取り専用です。"))
            .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true).padding(.bottom, 6)

        SyncOption(L("core.file", en: "Database", ja: "データベース"),
                   subtitle: L("core.fileSub", en: "{p} · {t} tracks · {pl} playlists · {l} liked", ja: "{p} · {t} 曲 · プレイリスト {pl} · お気に入り {l}",
                                ["p": core.paths?.db.path ?? "", "t": n(r["present"]), "pl": n(r["playlists"]), "l": n(r["likes"])])) {
            HStack(spacing: Tokens.s2) {
                FlatButton(L("core.import", en: "Import report", ja: "読み込み結果"), active: showImport, compact: true) { showImport.toggle() }
                FlatButton(L("core.reveal", en: "Show in Finder", ja: "Finder で表示"), compact: true) {
                    if let u = core.paths?.db { NSWorkspace.shared.activateFileViewerSelecting([u]) }
                }
            }
        }
        if showImport { importReport(core) }

        ForEach(core.folders) { f in
            SyncOption(L("core.folder", en: "Watched folder (read only)", ja: "監視フォルダー (読み取り専用)"), subtitle: folderText(f, core)) {
                HStack(spacing: Tokens.s2) {
                    SyncLED(on: f.status == "ok", busy: core.status?.scan.running == true)
                    FlatButton(L("core.rescan", en: "Rescan", ja: "再スキャン"), icon: "arrow.clockwise", compact: true) { core.rescan() }
                        .disabled(core.status?.scan.running == true)
                        .tip(L("core.rescanTip", en: "Look for new, moved and missing files now (changes are also picked up as they happen)", ja: "新しい・移動した・見つからないファイルを今すぐ探します (変更は普段から自動で反映されます)"))
                }
            }
        }

        let a = core.analysis
        SyncOption(L("core.analysis", en: "Analysis", ja: "解析"), subtitle: analysisText(core)) {
            HStack(spacing: Tokens.s2) {
                SyncLED(on: core.analysisRunning, busy: !(core.status?.analysis.current.isEmpty ?? true))
                // Pause / Resume only when there is work to pause or resume (QA: RESUME showed with nothing to do).
                if a.waiting > 0 {
                    FlatButton(core.analysisRunning ? L("core.pause", en: "Pause", ja: "一時停止") : L("core.resume", en: "Resume", ja: "再開"),
                               icon: core.analysisRunning ? "pause.fill" : "play.fill", compact: true) { core.setAnalysis(running: !core.analysisRunning) }
                        .fixedSize()
                }
                FlatButton(L("core.why", en: "Details", ja: "詳細"), active: showWhy, compact: true) { showWhy.toggle() }.fixedSize()
            }
        }
        progressBar(core)
        if showWhy { why(core) }
        BeatlabTrackerRow(core: core.core)   // [beatlab] which beat tracker makes the grids
        SecfuseSectionsRow(core: core.core)    // [fuse] what makes the sections (auto / analysis / model)

        SyncOption(L("core.backups", en: "Backups", ja: "バックアップ"), subtitle: backupText(core)) {
            HStack(spacing: Tokens.s2) {
                FlatButton(L("core.backupNow", en: "Back up now", ja: "今すぐバックアップ"), compact: true) { core.backupIfDue(force: true) }
                FlatButton(L("core.reveal", en: "Show in Finder", ja: "Finder で表示"), compact: true) {
                    if let u = core.paths?.backups { NSWorkspace.shared.open(u) }
                }
            }
        }
        if let e = core.lastBackupError { SyncNote(text: e, kind: .error) }
    }

    // MARK: rows

    func n(_ v: Any?) -> String { (v as? Int).map { $0.formatted() } ?? "–" }

    func folderText(_ f: CoreWatchFolder, _ core: CoreModel) -> String {
        var s = L("core.folderSub", en: "{p} · {n} tracks", ja: "{p} · {n} 曲", ["p": f.path, "n": f.tracks.formatted()])
        if let p = core.status?.scan, p.running {
            // The first moments of a scan don't know the file count yet: no "0/0".
            s += " · " + (p.total > 0 ? L("core.scanning", en: "scanning {d} of {t}", ja: "スキャン中 {t} 件中 {d} 件", ["d": p.done.formatted(), "t": max(p.total, p.done).formatted()])
                                       : L("core.scanningStart", en: "scanning…", ja: "スキャン中…"))
        } else if let st = f.lastScanStats {
            s += " · " + L("core.lastScan", en: "last scan: {s} files, {n} new, {m} moved, {x} missing", ja: "前回のスキャン: {s} ファイル・新規 {n}・移動 {m}・見つからない {x}",
                           ["s": st.seen, "n": st.new, "m": st.moved, "x": st.missing])
        }
        if let e = f.error { s += " · \(e)" }
        return s
    }

    /// Settings › Analysis, in tracks (AnalysisSummary: the same numbers as the top bar and Sound features).
    func analysisText(_ core: CoreModel) -> String {
        let a = core.analysis
        let r = core.report, bpm = r["bpm_sources"] as? [String: Any] ?? [:], key = r["key_sources"] as? [String: Any] ?? [:]
        var s = a.tracks == 0 ? L("core.anNone", en: "Nothing queued.", ja: "待ちはありません。")
            : L("core.anTracks", en: "BPM, beat grid, key, waveform and sections: {d} of {a} tracks analyzed", ja: "BPM・グリッド・キー・波形・セクション: {a} 曲中 {d} 曲を解析済み",
                ["d": a.analysed.formatted(), "a": a.tracks.formatted()])
        if a.waiting > 0 { s += " · " + L("core.anWaiting", en: "{n} waiting", ja: "待機 {n} 曲", ["n": a.waiting.formatted()]) }
        if a.failed > 0 { s += " · " + L("core.anFailed", en: "{n} couldn't be analyzed (Details)", ja: "解析できなかった曲 {n} (詳細)", ["n": a.failed.formatted()]) }
        if a.waiting > 0 && !core.analysisRunning { s += " · " + L("core.paused", en: "paused", ja: "一時停止中") }
        else if core.status?.analysis.paused == true, a.waiting > 0 {   // [crashproof]
            s += " · " + L("core.heldPlaying", en: "held while a deck plays (resumes 20 s after the music stops)", ja: "デッキ再生中は保留（停止の 20 秒後に再開）")
        }
        s += ". " + L("core.anKeep", en: "rekordbox's BPM ({b}) and key ({k}) stay in use; Summit's own results are kept next to them ({ab} BPM, {ak} keys so far) for when you switch a track over.",
                      ja: "rekordbox の BPM ({b}) とキー ({k}) をそのまま使います。Summit の解析結果はその横に保存されます (BPM {ab}・キー {ak})。",
                      ["b": n(bpm["imported_rekordbox"]), "k": n(key["imported"]), "ab": n(bpm["analysis_stored"]), "ak": n(key["analysis_stored"])])
        return s
    }

    @ViewBuilder func progressBar(_ core: CoreModel) -> some View {
        let a = core.analysis
        if a.tracks > 0 && a.waiting > 0 {
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    Rectangle().fill(Tokens.line).frame(height: 2)
                    Rectangle().fill(Tokens.accent).frame(width: g.size.width * CGFloat(a.analysed) / CGFloat(max(a.tracks, 1)), height: 2)
                }
            }
            .frame(height: 2).padding(.bottom, Tokens.s2)
        }
    }

    @ViewBuilder func why(_ core: CoreModel) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            let counts = core.status?.analysis.counts ?? [:]
            ForEach(counts.keys.sorted(), id: \.self) { k in
                let m = counts[k] ?? [:]
                Text(L("core.whyKind", en: "{k}: {d} done · {q} waiting · {r} running · {f} failed", ja: "{k}: 完了 {d} · 待機 {q} · 実行中 {r} · 失敗 {f}",
                       ["k": k, "d": m["done"] ?? 0, "q": m["queued"] ?? 0, "r": m["running"] ?? 0, "f": m["failed"] ?? 0]))
                    .font(Typo.mono(11)).foregroundStyle(Tokens.muted)
            }
            if let cur = core.status?.analysis.current, !cur.isEmpty {
                Text(L("core.now", en: "Now: {t}", ja: "解析中: {t}", ["t": cur.joined(separator: ", ")])).font(Typo.small).foregroundStyle(Tokens.muted)
            }
            Text(L("core.whyNote", en: "Analysis runs in the background at the lowest priority, so playback and Perform come first. A track is analyzed once; a changed file is analyzed again. Your own grid and key edits are never replaced.",
                   ja: "解析は最低優先度のバックグラウンドで動き、再生と Perform が優先されます。ファイルが変わると再解析します。手で直したグリッドやキーは上書きされません。"))
                .font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
            if !core.failures.isEmpty {
                HStack {
                    Text(L("core.failedHead", en: "Couldn't analyze", ja: "解析できなかった曲")).labelStyle(10, color: Tokens.tube, tracking: 1.4)
                    Spacer()
                    FlatButton(L("core.retry", en: "Try again", ja: "再試行"), compact: true) { core.retryFailed() }
                }
                .padding(.top, 6)
                ForEach(core.failures.prefix(50)) { f in
                    VStack(alignment: .leading, spacing: 1) {
                        Text("\(f.title.isEmpty ? f.path : f.title) · \(f.kind)").font(Typo.body(12)).foregroundStyle(Tokens.text).lineLimit(1)
                        Text(f.error).font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(2).textSelection(.enabled)
                    }
                }
            }
        }
        .padding(.leading, Tokens.s3).padding(.bottom, Tokens.s3)
    }

    @ViewBuilder func importReport(_ core: CoreModel) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            if let at = core.importedAt {
                Text(L("core.importedAt", en: "Imported {d} from a copy of summit.db in {ms} ms.", ja: "{d} に summit.db のコピーから読み込みました ({ms} ms)。",
                       ["d": at.formatted(date: .abbreviated, time: .shortened), "ms": core.importMS]))
                    .font(Typo.small).foregroundStyle(Tokens.muted)
            }
            ForEach(core.importRows) { row in
                HStack {
                    Text(row.what).font(Typo.body(12)).foregroundStyle(Tokens.text)
                    Spacer()
                    Text("\(row.source.formatted()) → \(row.written.formatted())").font(Typo.mono(11))
                        .foregroundStyle(row.written < row.source ? Color(syncHex: 0xFFC46B) : Tokens.muted)
                }
                .frame(maxWidth: 460)
            }
            ForEach(core.importNotes.prefix(20), id: \.self) { Text($0).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(2) }
        }
        .padding(.leading, Tokens.s3).padding(.bottom, Tokens.s3)
    }

    func backupText(_ core: CoreModel) -> String {
        let dir = core.paths?.backups.path ?? ""
        guard let last = core.backups.first else { return L("core.noBackup", en: "One copy a day, the last 7 kept, in {d}. None yet.", ja: "1 日 1 回コピーし、最新 7 個を {d} に残します。まだありません。", ["d": dir]) }
        return L("core.backupText", en: "One copy a day, the last 7 kept, in {d}. Latest: {f} ({n} kept).", ja: "1 日 1 回コピーし、最新 7 個を {d} に残します。最新: {f} ({n} 個)。",
                 ["d": dir, "f": last.lastPathComponent, "n": core.backups.count])
    }
}
