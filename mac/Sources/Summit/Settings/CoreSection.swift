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
    @State private var showBackups = false

    var body: some View {
        let core = app.core
        VStack(alignment: .leading, spacing: 0) {
            SyncHead(L("core.title", en: "Library database"))
            switch core.phase {
            case .off:
                SyncNote(text: L("core.off", en: "No library database in this window."))
            case .failed(let m):
                SyncNote(text: L("core.failedNote2", en: "Didn't open: {m}. {h}", ["m": m, "h": LibraryRecovery.hint(core)]), kind: .error)
                LibraryRecovery().padding(.vertical, Tokens.s2)
            case .importing, .opening:
                HStack { ProgressView().controlSize(.small); Text(app.coreLoadingText ?? "").font(Typo.small).foregroundStyle(Tokens.muted) }
            case .ready:
                ready(core)
            }
        }
        .screenTask {   // [swshell] only while Settings is shown: it is kept alive, a plain .task went on behind every screen
            await app.core.refresh()
            while !Task.isCancelled {
                SettingsPolls.hit("core")
                try? await Task.sleep(for: .seconds(2))
                guard !Task.isCancelled else { break }
                await app.core.refresh(light: !(showWhy || showImport))
            }
        }
    }

    @ViewBuilder func ready(_ core: CoreModel) -> some View {
        let r = core.report
        Text(L("core.sub", en: "Your library, playlists, likes, cues and analysis live in one file on this Mac. Your music files are only read, never changed."))
            .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true).padding(.bottom, 6)

        SyncOption(L("core.file", en: "Database"),
                   subtitle: L("core.fileSub", en: "{t} tracks · {pl} playlists · {l} liked",
                                ["t": n(r["present"]), "pl": n(r["playlists"]), "l": n(r["likes"])])) {
            HStack(spacing: Tokens.s2) {
                FlatButton(L("core.why", en: "Details"), active: showImport, compact: true) { showImport.toggle() }
                FlatButton(L("core.reveal", en: "Show in Finder"), compact: true) {
                    if let u = core.paths?.db { NSWorkspace.shared.activateFileViewerSelecting([u]) }
                }
            }
        }
        if showImport { importReport(core) }

        Color.clear.frame(height: 0).id("row.folder")
        ForEach(core.folders) { f in
            SyncOption(L("core.folder", en: "Watched folder (read only)"), subtitle: folderText(f, core)) {
                HStack(spacing: Tokens.s2) {
                    SyncLED(on: f.status == "ok", busy: core.status?.scan.running == true)
                    FlatButton(L("core.rescan", en: "Rescan"), icon: "arrow.clockwise", compact: true) { core.rescan() }
                        .disabled(core.status?.scan.running == true)
                        .tip(L("core.rescanTip", en: "Look for new, moved and missing files now (changes are also picked up as they happen)"))
                }
            }
        }

        let a = core.analysis
        Color.clear.frame(height: 0).id("row.analysis")
        SyncOption(L("si.analysis", en: "Track analysis"), subtitle: analysisText(core)) {
            HStack(spacing: Tokens.s2) {
                SyncLED(on: core.analysisRunning, busy: !(core.status?.analysis.current.isEmpty ?? true))
                // Pause / Resume only when there is work to pause or resume (QA: RESUME showed with nothing to do).
                if a.waiting > 0 {
                    FlatButton(core.analysisRunning ? L("core.pause", en: "Pause") : L("core.resume", en: "Resume"),
                               icon: core.analysisRunning ? "pause.fill" : "play.fill", compact: true) { core.setAnalysis(running: !core.analysisRunning) }
                        .fixedSize()
                }
                FlatButton(L("core.why", en: "Details"), active: showWhy, compact: true) { showWhy.toggle() }.fixedSize()
            }
        }
        progressBar(core)
        if showWhy { why(core) }
        BeatlabTrackerRow(core: core.core).id("row.grids")   // [beatlab] which beat tracker makes the grids
        SecfuseSectionsRow(core: core.core).id("row.sections")    // [fuse] what makes the sections (auto / analysis / model)

        Color.clear.frame(height: 0).id("row.backups")
        SyncOption(L("core.backups", en: "Backups"), subtitle: backupText(core)) {
            HStack(spacing: Tokens.s2) {
                FlatButton(L("core.putBack", en: "Put one back…"), active: showBackups, compact: true) { showBackups.toggle() }
                    .disabled(core.backups.isEmpty)
                FlatButton(L("core.backupNow", en: "Back up now"), compact: true) { core.backupIfDue(force: true) }
                FlatButton(L("core.reveal", en: "Show in Finder"), compact: true) {
                    if let u = core.paths?.backups { NSWorkspace.shared.open(u) }
                }
            }
        }
        if let b = core.stagedBackup {
            HStack(spacing: Tokens.s2) {
                SyncNote(text: L("core.staged", en: "The copy from {d} replaces your library when Summit next starts. The library as it is now is kept in the “replaced” folder next to it.", ["d": day(b)]), kind: .warn)
                FlatButton(L("cancel"), compact: true) { core.stageRestore(nil) }.fixedSize()
            }
        }
        if showBackups { backupList(core.backupCopies) { core.stageRestore($0) } }
        if let e = core.restoreError {
            SyncNote(text: L("core.restoreFailed", en: "The backup you picked couldn't be put back: {e}. Your library is as it was.", ["e": e]), kind: .error)
        }
        if let e = core.lastBackupError { SyncNote(text: e, kind: .error) }
    }

    // MARK: putting a daily copy back

    func day(_ b: CoreBackup) -> String {
        GigCheck.backupDay(b.id)?.formatted(date: .abbreviated, time: .omitted) ?? b.id
    }

    @ViewBuilder func backupList(_ all: [CoreBackup], pick: @escaping (CoreBackup) -> Void) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(all) { b in
                HStack(spacing: Tokens.s3) {
                    Text(day(b)).font(Typo.body(12)).foregroundStyle(Tokens.text)
                    Text(ByteCountFormatter.string(fromByteCount: Int64(b.bytes), countStyle: .file)).font(Typo.mono(11)).foregroundStyle(Tokens.muted)
                    Spacer()
                    FlatButton(L("core.putBackOne", en: "Put back"), compact: true) { pick(b) }
                }
                .frame(maxWidth: 460)
            }
        }
        .padding(.leading, Tokens.s3).padding(.vertical, Tokens.s2)
    }

    // MARK: rows

    func n(_ v: Any?) -> String { (v as? Int).map { $0.formatted() } ?? "–" }

    func folderText(_ f: CoreWatchFolder, _ core: CoreModel) -> String {
        var s = L("core.folderSub", en: "{p} · {n} tracks", ["p": f.path, "n": f.tracks.formatted()])
        if let p = core.status?.scan, p.running {
            // The first moments of a scan don't know the file count yet: no "0/0".
            s += " · " + (p.total > 0 ? L("core.scanning", en: "scanning {d} of {t}", ["d": p.done.formatted(), "t": max(p.total, p.done).formatted()])
                                       : L("core.scanningStart", en: "scanning…"))
        } else if let st = f.lastScanStats {
            s += " · " + L("core.lastScan", en: "last scan: {s} files, {n} new, {m} moved, {x} missing",
                           ["s": st.seen, "n": st.new, "m": st.moved, "x": st.missing])
        }
        if let e = f.error { s += " · \(e)" }
        return s
    }

    /// Settings › Analysis, in tracks (AnalysisSummary: the same numbers as the top bar and Sound features).
    func analysisText(_ core: CoreModel) -> String {
        let a = core.analysis
        var s = a.tracks == 0 ? L("core.anNone", en: "Nothing queued.")
            : L("core.anTracks", en: "BPM, beat grid, key, waveform and sections: {d} of {a} tracks analyzed",
                ["d": a.analysed.formatted(), "a": a.tracks.formatted()])
        if a.waiting > 0 { s += " · " + L("core.anWaiting", en: "{n} waiting", ["n": a.waiting.formatted()]) }
        if a.failed > 0 { s += " · " + L("core.anFailed", en: "{n} couldn't be analyzed (Details)", ["n": a.failed.formatted()]) }
        if a.waiting > 0 && !core.analysisRunning { s += " · " + L("core.paused", en: "paused") }
        else if core.status?.analysis.paused == true, a.waiting > 0 {   // [crashproof]
            s += " · " + L("core.heldPlaying", en: "held while a deck plays (resumes 20 s after the music stops)")
        }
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
            let r = core.report, bpm = r["bpm_sources"] as? [String: Any] ?? [:], key = r["key_sources"] as? [String: Any] ?? [:]
            Text(L("core.anKeep", en: "rekordbox's BPM ({b}) and key ({k}) stay in use; Summit's own results are kept next to them ({ab} BPM, {ak} keys so far) for when you switch a track over.",
                      ["b": n(bpm["imported_rekordbox"]), "k": n(key["imported"]), "ab": n(bpm["analysis_stored"]), "ak": n(key["analysis_stored"])]))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            ForEach(counts.keys.sorted(), id: \.self) { k in
                let m = counts[k] ?? [:]
                Text(L("core.whyKind", en: "{k}: {d} done · {q} waiting · {r} running · {f} failed",
                       ["k": k, "d": m["done"] ?? 0, "q": m["queued"] ?? 0, "r": m["running"] ?? 0, "f": m["failed"] ?? 0]))
                    .font(Typo.mono(11)).foregroundStyle(Tokens.muted)
            }
            if let cur = core.status?.analysis.current, !cur.isEmpty {
                Text(L("core.now", en: "Now: {t}", ["t": cur.joined(separator: ", ")])).font(Typo.small).foregroundStyle(Tokens.muted)
            }
            Text(L("core.whyNote", en: "Analysis runs in the background at the lowest priority, so playback and Perform come first. A track is analyzed once; a changed file is analyzed again. Your own grid and key edits are never replaced."))
                .font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
            if !core.failures.isEmpty {
                HStack {
                    Text(L("core.failedHead", en: "Couldn't analyze")).labelStyle(10, color: Tokens.tube, tracking: 1.4)
                    Spacer()
                    FlatButton(L("core.retry", en: "Try again"), compact: true) { core.retryFailed() }
                }
                .padding(.top, 6)
                ForEach(core.failures.prefix(50)) { f in
                    VStack(alignment: .leading, spacing: 1) {
                        Text("\(f.title.isEmpty ? f.path : f.title) · \(f.kind)").font(Typo.body(12)).foregroundStyle(Tokens.text).lineLimit(1)
                        SelectableLabel(text: f.error, font: Typo.nsBody(11), color: NSColor(Tokens.danger), lines: 2)
                    }
                }
            }
        }
        .padding(.leading, Tokens.s3).padding(.bottom, Tokens.s3)
    }

    @ViewBuilder func importReport(_ core: CoreModel) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            if let p = core.paths?.db.path { SelectableLabel(text: p, font: Typo.nsMono(11), color: NSTokens.muted) }
            if let at = core.importedAt {
                Text(L("core.importedAt", en: "Imported {d} from a copy of summit.db in {ms} ms.",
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
        guard let last = core.backups.first else { return L("core.noBackup2", en: "Summit keeps one copy a day, the last 7. None yet.") }
        let day = GigCheck.backupDay(last.lastPathComponent)?.formatted(date: .abbreviated, time: .omitted) ?? last.lastPathComponent
        return L("core.backupText2", en: "Summit keeps one copy a day, the last 7. Latest: {d}.", ["d": day])
    }
}

/// The library database is missing or didn't open: try again, put one of the daily copies back, or start over from the
/// old library (the failure screen and Settings).
struct LibraryRecovery: View {
    @Environment(AppModel.self) private var app

    static func hint(_ core: CoreModel) -> String {
        core.failedLocked ? L("core.hint.locked", en: "Another program is using it: quit that one, then try again.")
            : core.recovery?.backups.isEmpty ?? true ? L("core.hint.none", en: "There is no backup to put back.")
            : core.recovery?.reason == .missing ? L("core.hint.missing", en: "Try again if its drive is back, or put a daily backup in its place.")
            : L("core.hint", en: "Try again, or put a daily backup back in its place. The file that didn't open is kept.")
    }

    var body: some View {
        let core = app.core
        HStack(spacing: Tokens.s2) {
            FlatButton(L("set.retry", en: "Try again"), icon: "arrow.clockwise", kind: .primary) { Task { await app.reopenCore() } }
            if let r = core.recovery, !core.failedLocked {
                if !r.backups.isEmpty {
                    Menu {
                        ForEach(r.backups) { b in Button(Self.day(b)) { Task { await app.reopenCore(.backup(b)) } } }
                    } label: { Text(L("core.restore", en: "Restore a backup")) }
                        .menuStyle(.borderlessButton).fixedSize()
                        .uiAnchor("core.restore")
                }
                if r.canImportOld {
                    FlatButton(L("core.importOld", en: "Import the old library")) { Task { await app.reopenCore(.oldLibrary) } }
                        .tip(L("core.importOldTip", en: "Start over from the library Summit had before this one. Newer cues, playlists and tags are not in it."))
                }
            }
        }
        .disabled(app.reopening)
        .fixedSize()
    }

    /// The copy's day: "Friday, December 25, 2026".
    static func day(_ b: CoreBackup) -> String { GigCheck.backupDay(b.id)?.formatted(date: .complete, time: .omitted) ?? b.id }
}
