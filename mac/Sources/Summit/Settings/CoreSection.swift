import AppKit
import PerformEngine
import SummitCoreKit
import SummitKit
import SummitUI
import SwiftUI

/// Settings › Library database: Summit's own database (perform/core). Where it is, what the first-run import
/// brought across, the watched music folder (read only) and its scans, background analysis (progress, pause, and
/// why a track isn't analysed), daily backups, and keeping the phone in step through the Summit helper.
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
                SyncNote(text: L("core.off", en: "Off in this window (a test server or SUMMIT_CORE=0): everything comes from the Summit service.", ja: nil))
            case .failed(let m):
                SyncNote(text: L("core.failedNote", en: "Didn't open: {m}. The app uses the Summit helper until this is fixed.", ja: nil, ["m": m]), kind: .error)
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
                   subtitle: "\(core.paths?.db.path ?? "") · \(n(r["present"])) tracks · \(n(r["playlists"])) playlists · \(n(r["likes"])) liked") {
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
                        .tip(L("core.rescanTip", en: "Look for new, moved and missing files now (changes are also picked up as they happen)", ja: nil))
                }
            }
        }

        SyncOption(L("core.analysis", en: "Analysis", ja: "解析"), subtitle: analysisText(core)) {
            HStack(spacing: Tokens.s2) {
                SyncLED(on: core.analysisRunning, busy: !(core.status?.analysis.current.isEmpty ?? true))
                FlatButton(core.analysisRunning ? L("core.pause", en: "Pause", ja: "一時停止") : L("core.resume", en: "Resume", ja: "再開"),
                           icon: core.analysisRunning ? "pause.fill" : "play.fill", compact: true) { core.setAnalysis(running: !core.analysisRunning) }
                FlatButton(L("core.why", en: "Details", ja: "詳細"), active: showWhy, compact: true) { showWhy.toggle() }
            }
        }
        progressBar(core)
        if showWhy { why(core) }
        BeatlabTrackerRow(core: core.core)   // [beatlab] which beat tracker makes the grids

        SyncOption(L("core.backups", en: "Backups", ja: "バックアップ"), subtitle: backupText(core)) {
            HStack(spacing: Tokens.s2) {
                FlatButton(L("core.backupNow", en: "Back up now", ja: "今すぐバックアップ"), compact: true) { core.backupIfDue(force: true) }
                FlatButton(L("core.reveal", en: "Show in Finder", ja: "Finder で表示"), compact: true) {
                    if let u = core.paths?.backups { NSWorkspace.shared.open(u) }
                }
            }
        }
        if let e = core.lastBackupError { SyncNote(text: e, kind: .error) }

        if let b = app.bridge { PhoneBridgeRows(bridge: b) }
    }

    // MARK: rows

    func n(_ v: Any?) -> String { (v as? Int).map { $0.formatted() } ?? "–" }

    func folderText(_ f: CoreWatchFolder, _ core: CoreModel) -> String {
        var s = "\(f.path) · \(f.tracks.formatted()) tracks"
        if let p = core.status?.scan, p.running { s += " · scanning \(p.done)/\(max(p.total, p.done))" }
        else if let st = f.lastScanStats {
            s += " · last scan: \(st.seen) files, \(st.new) new, \(st.moved) moved, \(st.missing) missing"
        }
        if let e = f.error { s += " · \(e)" }
        return s
    }

    func totals(_ core: CoreModel) -> (done: Int, all: Int, failed: Int) {
        let c = core.status?.analysis.counts ?? [:]
        var done = 0, all = 0, failed = 0
        for (_, m) in c { for (st, k) in m { all += k; if st == "done" { done += k }; if st == "failed" { failed += k; done += k } } }
        return (done, all, failed)
    }

    func analysisText(_ core: CoreModel) -> String {
        let t = totals(core)
        let r = core.report, bpm = r["bpm_sources"] as? [String: Any] ?? [:], key = r["key_sources"] as? [String: Any] ?? [:]
        var s = t.all == 0 ? L("core.anNone", en: "Nothing queued.", ja: "待ちはありません。")
            : L("core.anProgress", en: "BPM, beat grid, key, waveform and loudness: {d} of {a} done", ja: "BPM・グリッド・キー・波形・ラウドネス: {a} 件中 {d} 件完了",
                ["d": t.done.formatted(), "a": t.all.formatted()])
        if t.failed > 0 { s += " · \(t.failed) failed" }
        if !core.analysisRunning && t.done < t.all { s += " · " + L("core.paused", en: "paused", ja: "一時停止中") }
        s += ". " + L("core.anKeep", en: "rekordbox's BPM ({b}) and key ({k}) stay in use; Summit's own results are kept next to them ({ab} BPM, {ak} keys so far) for when you switch a track over.",
                      ja: "rekordbox の BPM ({b}) とキー ({k}) をそのまま使います。Summit の解析結果はその横に保存されます (BPM {ab}・キー {ak})。",
                      ["b": n(bpm["imported_rekordbox"]), "k": n(key["imported"]), "ab": n(bpm["analysis_stored"]), "ak": n(key["analysis_stored"])])
        return s
    }

    @ViewBuilder func progressBar(_ core: CoreModel) -> some View {
        let t = totals(core)
        if t.all > 0 {
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    Rectangle().fill(Tokens.line).frame(height: 2)
                    Rectangle().fill(Tokens.accent).frame(width: g.size.width * CGFloat(t.done) / CGFloat(max(t.all, 1)), height: 2)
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
                Text("\(k): \(m["done"] ?? 0) done · \(m["queued"] ?? 0) waiting · \(m["running"] ?? 0) running · \(m["failed"] ?? 0) failed")
                    .font(Typo.mono(11)).foregroundStyle(Tokens.muted)
            }
            if let cur = core.status?.analysis.current, !cur.isEmpty {
                Text(L("core.now", en: "Now: {t}", ja: "解析中: {t}", ["t": cur.joined(separator: ", ")])).font(Typo.small).foregroundStyle(Tokens.muted)
            }
            Text(L("core.whyNote", en: "Analysis runs in the background at the lowest priority, so playback and Perform come first. A track is analysed once; a changed file is analysed again. Your own grid and key edits are never replaced.",
                   ja: "解析は最低優先度のバックグラウンドで動き、再生と Perform が優先されます。ファイルが変わると再解析します。手で直したグリッドやキーは上書きされません。"))
                .font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
            if !core.failures.isEmpty {
                HStack {
                    Text(L("core.failedHead", en: "Couldn't analyse", ja: "解析できなかった曲")).labelStyle(10, color: Tokens.tube, tracking: 1.4)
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
        guard let last = core.backups.first else { return L("core.noBackup", en: "One copy a day, the last 7 kept, in {d}. None yet.", ja: nil, ["d": dir]) }
        return L("core.backupText", en: "One copy a day, the last 7 kept, in {d}. Latest: {f} ({n} kept).", ja: nil,
                 ["d": dir, "f": last.lastPathComponent, "n": core.backups.count])
    }
}

/// Keeping the phone in step: the phone still syncs through the Summit helper (the Python service and the old
/// summit.db). Changes made there always come in; sending the Mac's edits out is the user's switch.
private struct PhoneBridgeRows: View {
    @Bindable var bridge: HelperBridge
    @State private var showLog = false

    var body: some View {
        SyncOption(L("core.phone", en: "Send Mac edits to the phone", ja: "Mac の編集をスマホへ送る"),
                   subtitle: L("core.phoneSub", en: "The phone and device sync still read the Summit helper's database. On: your playlist, folder and like edits on the Mac are sent to the helper (it writes its own summit.db) so the phone sees them. Off: the phone keeps the library as it was at the switch. Changes made on the phone always come in.",
                               ja: "スマホとデバイス同期はまだ Summit ヘルパーのデータベースを読みます。オン: Mac でのプレイリスト・フォルダー・お気に入りの変更をヘルパーへ送ります (ヘルパーが summit.db に書き込みます)。オフ: スマホは切り替え時点のまま。スマホでの変更は常に取り込みます。")) {
            Toggle("", isOn: $bridge.push).toggleStyle(.switch).controlSize(.small).labelsHidden().tint(Tokens.sign)
        }
        HStack(spacing: Tokens.s2) {
            Text(status).font(Typo.small).foregroundStyle(bridge.lastError == nil ? Tokens.muted : Color(syncHex: 0xFFC46B))
            Spacer()
            FlatButton(L("core.syncNow", en: "Check now", ja: "今すぐ確認"), compact: true) { Task { await bridge.sync() } }.disabled(bridge.syncing)
            if !bridge.events.isEmpty { FlatButton(L("core.log", en: "What changed", ja: "変更履歴"), active: showLog, compact: true) { showLog.toggle() } }
        }
        .padding(.bottom, 4)
        if showLog {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(bridge.events.prefix(30)) { e in
                    Text("\(e.at.formatted(date: .omitted, time: .shortened))  \(e.text)").font(Typo.small)
                        .foregroundStyle(e.conflict ? Color(syncHex: 0xFFC46B) : Tokens.muted)
                }
            }
            .padding(.leading, Tokens.s3)
        }
    }

    var status: String {
        if let e = bridge.lastError { return e }
        if let d = bridge.lastSync { return L("core.synced", en: "Checked the helper at {t}.", ja: "{t} に確認しました。", ["t": d.formatted(date: .omitted, time: .shortened)]) }
        return L("core.notSynced", en: "Not checked yet.", ja: "まだ確認していません。")
    }
}
