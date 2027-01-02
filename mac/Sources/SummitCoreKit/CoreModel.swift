// Summit's own library database in the app: where it lives, the first-run import from the old (Python-era) database,
// scanning + watching the music folder (read only), background analysis, daily backups, and the state the
// Settings › Library database section shows (trigger, progress, why).
import Foundation
import Observation
import PerformEngine
import SQLite3
import SummitKit

/// Where the core's files live. Tests and other agents' test servers never get the real paths (see `resolve`).
public struct CorePaths: Sendable, Equatable {
    /// summit-core.db
    public var db: URL
    /// The Python app's database, imported once from a copy (never opened for writing).
    public var legacy: URL
    /// The music folder to watch (read only).
    public var libraryRoot: String
    /// Daily rotating copies (keep 7).
    public var backups: URL
    public var keepBackups = 7

    public init(db: URL, legacy: URL, libraryRoot: String, backups: URL) {
        self.db = db; self.legacy = legacy; self.libraryRoot = libraryRoot; self.backups = backups
    }

    /// The paths for this launch (nil only when a snapshot has no database to copy).
    ///
    /// - `SUMMIT_CORE_DB` (+ `SUMMIT_LEGACY_DB`, `SUMMIT_LIBRARY_ROOT`): explicit paths (tests use scratch copies).
    /// - Snapshot / UI-test mode without `SUMMIT_CORE_DB`: a fresh read-only copy of the real database in a temp
    ///   folder (`snapshotCopy`), so a test never writes the real one.
    /// - Otherwise the real `~/summit/data/summit-core.db`.
    public static func resolve(env: [String: String] = ProcessInfo.processInfo.environment, testMode: Bool) -> CorePaths? {
        let home = FileManager.default.homeDirectoryForCurrentUser
        let root = env["SUMMIT_ROOT"].map { URL(fileURLWithPath: $0) } ?? home.appendingPathComponent("summit")
        let musicRoot = env["SUMMIT_LIBRARY_ROOT"] ?? home.appendingPathComponent("Music/Music/Media.localized").path
        if let p = env["SUMMIT_CORE_DB"], !p.isEmpty {
            let db = URL(fileURLWithPath: p)
            let legacy = env["SUMMIT_LEGACY_DB"].map { URL(fileURLWithPath: $0) } ?? db.deletingLastPathComponent().appendingPathComponent("summit.db")
            return CorePaths(db: db, legacy: legacy, libraryRoot: musicRoot,
                             backups: db.deletingLastPathComponent().appendingPathComponent("backups/core"))
        }
        let data = root.appendingPathComponent("data")
        if testMode { return snapshotCopy(of: data.appendingPathComponent("summit-core.db"), libraryRoot: musicRoot) }
        return CorePaths(db: data.appendingPathComponent("summit-core.db"), legacy: data.appendingPathComponent("summit.db"),
                         libraryRoot: musicRoot, backups: data.appendingPathComponent("backups/core"))
    }
}

extension CorePaths {
    /// A consistent copy (SQLite online backup, source opened read-only) of `real` in a new temp folder, for
    /// snapshots: nil when there is no database to copy. The copy is the app's database for that launch only.
    static func snapshotCopy(of real: URL, libraryRoot: String) -> CorePaths? {
        guard FileManager.default.fileExists(atPath: real.path) else { return nil }
        let tmp = FileManager.default.temporaryDirectory
        // Copies left by earlier snapshot launches whose process is gone (~200 MB each).
        for d in (try? FileManager.default.contentsOfDirectory(atPath: tmp.path)) ?? [] where d.hasPrefix("summit-snapshot-") {
            if let pid = Int32(d.dropFirst("summit-snapshot-".count)), kill(pid, 0) != 0 {
                try? FileManager.default.removeItem(at: tmp.appendingPathComponent(d))
            }
        }
        let dir = tmp.appendingPathComponent("summit-snapshot-\(ProcessInfo.processInfo.processIdentifier)")
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let db = dir.appendingPathComponent("summit-core.db")
        do { try CoreSetup.copyDatabase(from: real, to: db) } catch { return nil }
        return CorePaths(db: db, legacy: dir.appendingPathComponent("summit.db"), libraryRoot: libraryRoot,
                         backups: dir.appendingPathComponent("backups/core"))
    }
}

public enum CoreSetupError: Error, CustomStringConvertible {
    case copy(String)
    public var description: String { switch self { case .copy(let m): return "Couldn't copy the old database: \(m)" } }
}

public enum CoreSetup {
    /// A consistent copy of a SQLite database (WAL included) through SQLite's online backup, reading the source
    /// read-only. The source is never written.
    public static func copyDatabase(from src: URL, to dst: URL) throws {
        try? FileManager.default.removeItem(at: dst)
        var s: OpaquePointer?, d: OpaquePointer?
        guard sqlite3_open_v2(src.path, &s, SQLITE_OPEN_READONLY, nil) == SQLITE_OK, let s else {
            sqlite3_close(s); throw CoreSetupError.copy("can't open \(src.path)")
        }
        defer { sqlite3_close(s) }
        sqlite3_busy_timeout(s, 5000)
        guard sqlite3_open(dst.path, &d) == SQLITE_OK, let d else { sqlite3_close(d); throw CoreSetupError.copy("can't create \(dst.path)") }
        defer { sqlite3_close(d) }
        guard let b = sqlite3_backup_init(d, "main", s, "main") else {
            throw CoreSetupError.copy(String(cString: sqlite3_errmsg(d)))
        }
        var rc: Int32
        let deadline = Date().addingTimeInterval(15)
        var busyCount = 0
        let maxBusy = 100
        repeat {
            rc = sqlite3_backup_step(b, 256)
            if rc == SQLITE_BUSY || rc == SQLITE_LOCKED {
                busyCount += 1
                if busyCount >= maxBusy || Date() >= deadline {
                    sqlite3_backup_finish(b)
                    throw CoreSetupError.copy("database busy timeout")
                }
                usleep(50_000)
            }
        } while rc == SQLITE_OK || rc == SQLITE_BUSY || rc == SQLITE_LOCKED
        sqlite3_backup_finish(b)
        guard rc == SQLITE_DONE else { throw CoreSetupError.copy(String(cString: sqlite3_errstr(rc))) }
    }

    /// SQLite's own check of a whole file.
    static func check(_ db: URL) throws {
        var h: OpaquePointer?, st: OpaquePointer?
        defer { sqlite3_finalize(st); sqlite3_close(h) }
        guard sqlite3_open_v2(db.path, &h, SQLITE_OPEN_READWRITE, nil) == SQLITE_OK,
              sqlite3_prepare_v2(h, "PRAGMA quick_check(1)", -1, &st, nil) == SQLITE_OK, sqlite3_step(st) == SQLITE_ROW,
              let t = sqlite3_column_text(st, 0), String(cString: t) == "ok" else { throw CoreSetupError.copy("this copy is damaged too") }
    }

    /// First run: import a copy of the legacy database into a new core database at `paths.db`. The import goes to a
    /// side file that only becomes `summit-core.db` when it succeeded. Returns the import report (raw JSON).
    public static func importLegacy(_ paths: CorePaths) throws -> Data {
        let fm = FileManager.default
        try fm.createDirectory(at: paths.db.deletingLastPathComponent(), withIntermediateDirectories: true)
        let tmp = fm.temporaryDirectory.appendingPathComponent("summit-import-\(UUID().uuidString)")
        try fm.createDirectory(at: tmp, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: tmp) }
        let copy = tmp.appendingPathComponent("summit.db")
        try copyDatabase(from: paths.legacy, to: copy)
        let side = paths.db.deletingLastPathComponent().appendingPathComponent(paths.db.lastPathComponent + ".importing")
        for x in ["", "-wal", "-shm"] { try? fm.removeItem(atPath: side.path + x) }
        var report = Data()
        do {
            let core = try SummitCore(path: side.path)
            var p: [String: CoreJSON] = ["source": .string(copy.path)]
            if fm.fileExists(atPath: paths.libraryRoot) { p["library_root"] = .string(paths.libraryRoot) }
            report = try core.callRaw("legacy.import", String(decoding: try JSONEncoder().encode(p), as: UTF8.self))
            if let o = try? JSONSerialization.jsonObject(with: report) as? [String: Any], let e = o["error"] as? String {
                throw CoreSetupError.copy(e)
            }
            // Keep the report in the database for Settings › Library database.
            if let o = try? JSONSerialization.jsonObject(with: report) as? [String: Any], let ok = o["ok"] {
                let v: [String: Any] = ["value": ["report": ok, "at": Date().timeIntervalSince1970, "source": paths.legacy.path], "key": "import_report"]
                _ = try core.callRaw("settings.set", String(decoding: try JSONSerialization.data(withJSONObject: v), as: UTF8.self))
                // The first open re-reads every file once (album artist, label, art …), however the import was started.
                _ = try core.callRaw("settings.set", #"{"key": "needs_full_scan", "value": true}"#)
            }
        }   // closed here: the WAL is checkpointed into the file
        for x in ["-wal", "-shm"] { try? fm.removeItem(atPath: side.path + x) }
        try fm.moveItem(at: side, to: paths.db)
        return report
    }
}

/// The analysis / scan / database state for the UI.
@MainActor @Observable
public final class CoreModel {
    public enum Phase: Equatable { case off, opening, importing, ready, failed(String) }

    public struct ImportRow: Identifiable, Hashable { public var what: String; public var source: Int; public var written: Int; public var id: String { what } }
    public struct Failure: Identifiable, Hashable { public var id: String; public var title: String; public var kind: String; public var error: String; public var path: String }

    public private(set) var phase: Phase = .off
    public let paths: CorePaths?
    public private(set) var backend: CoreBackend?
    /// Native services agent: the built-in phone sync / device sync (NativeServices.swift).
    public private(set) var services: NativeServices?
    public var core: SummitCore? { backend?.core }

    public private(set) var status: CoreStatus?
    public private(set) var report: [String: Any] = [:]
    public private(set) var importRows: [ImportRow] = []
    public private(set) var importNotes: [String] = []
    public private(set) var importedAt: Date?
    public private(set) var importMS = 0
    public private(set) var failures: [Failure] = []
    public private(set) var folders: [CoreWatchFolder] = []
    public private(set) var backups: [URL] = []
    public private(set) var lastBackupError: String?
    /// The import happened in this launch (the shell says so once).
    public private(set) var importedThisLaunch = false
    /// Called when tracks were added / removed / changed by a scan (reload the library).
    @ObservationIgnored public var onLibraryChanged: (@MainActor () -> Void)?
    /// [swperf] Analysis jobs ended (or the queue moved): what was read from the analysis may be out of date.
    @ObservationIgnored public var onAnalysisChanged: (@MainActor (SummitCore) -> Void)?
    @ObservationIgnored private var lastTrackCount: Int?
    @ObservationIgnored private var lastScanAt: Int64?
    @ObservationIgnored private var pollTask: Task<Void, Never>?

    public var isOn: Bool { backend != nil }
    public var analysisWorkers = 2
    /// [swperf] What Live mode holds back and gives back.
    public let liveGate = CoreLiveGate()
    /// `SUMMIT_CORE_ANALYSIS=0` (tests): don't start analysis workers.
    public var analysisEnabled = ProcessInfo.processInfo.environment["SUMMIT_CORE_ANALYSIS"] != "0"

    /// Snapshot / UI-test launch: no phone listener, no folder watching side effects beyond the scratch copy.
    public let testMode: Bool

    public init(paths: CorePaths?, testMode: Bool = false) {
        self.paths = paths
        self.testMode = testMode
    }

    // MARK: recovery (CoreRecovery.swift)

    /// Set with `phase == .failed` when the database is missing or won't open: what the "library didn't open" screen
    /// offers. Nothing was imported, replaced or rotated meanwhile.
    public private(set) var recovery: CoreRecovery?
    /// A copy that Settings put back at this launch failed: why (the library itself opened as before).
    public private(set) var restoreError: String?
    /// The daily copy that replaces the library at the next launch.
    public private(set) var stagedBackup: CoreBackup?
    /// Called when the library opened after a recovery (the app loads it as at launch).
    @ObservationIgnored public var onRecovered: (@MainActor () async -> Void)?
    @ObservationIgnored private var api: APIClient?

    /// Put `backup` in the missing or damaged database's place and open it.
    /// Not while another program has it open. `replacedFolder` says where the old file went.
    public func restore(_ backup: CoreBackup) async {
        guard !failedLocked else { return }
        await recover { try CoreSetup.restore(backup.url, $0) }
    }
    /// Where the last recovery put the file it replaced (nil: there was none).
    public private(set) var replacedFolder: URL?

    /// Start over from the old library. The daily copies so far are kept apart from the new ones.
    public func importOldLibrary() async {
        guard !failedLocked else { return }
        await recover(importing: true) { p in
            guard FileManager.default.fileExists(atPath: p.legacy.path) else { throw CoreSetupError.copy("no database at \(p.legacy.path)") }
            try CoreSetup.keepBackups(p)
            return try CoreSetup.setAside(p)
        }
    }

    /// Try to open the database again as it is (a drive that came back, a file put back by hand).
    public func retryOpen() async { await recover { _ in nil } }

    private func recover(importing: Bool = false, _ work: @escaping @Sendable (CorePaths) throws -> URL?) async {
        guard let paths, let api, backend == nil, recovery != nil, phase != .opening, phase != .importing else { return }
        phase = importing ? .importing : .opening
        do { replacedFolder = try await Task.detached(priority: .userInitiated) { try work(paths) }.value } catch {
            replacedFolder = nil
            phase = .failed("\(error)")
            recovery?.backups = CoreSetup.backups(paths)
            return
        }
        await start(api: api)
        if phase == .ready { await onRecovered?() }
    }

    /// Settings: replace the library with `backup` at the next launch (nil: don't).
    public func stageRestore(_ backup: CoreBackup?) {
        guard let paths else { return }
        do { try CoreSetup.stage(backup, paths); lastBackupError = nil } catch { lastBackupError = "\(error)" }
        stagedBackup = CoreSetup.staged(paths)
    }

    /// Open (importing first if there never was a database), install the data source on `api`, start scanning,
    /// watching and analysing in the background. A database that is gone or won't open stops here with `recovery`.
    public func start(api: APIClient) async {
        guard let paths else { phase = .off; return }
        self.api = api
        recovery = nil
        restoreError = nil
        do { try await Task.detached(priority: .userInitiated) { try CoreSetup.applyStaged(paths) }.value } catch { restoreError = "\(error)" }
        let canImport = FileManager.default.fileExists(atPath: paths.legacy.path)
        if CoreSetup.databaseLost(paths) {
            recovery = CoreRecovery(reason: .missing, backups: CoreSetup.backups(paths), canImportOld: canImport)
            phase = .failed(recovery!.message)
            return
        }
        let fresh = !FileManager.default.fileExists(atPath: paths.db.path)
        phase = fresh ? .importing : .opening
        do {
            if fresh {
                guard FileManager.default.fileExists(atPath: paths.legacy.path) else {
                    throw CoreSetupError.copy("no database at \(paths.legacy.path)")
                }
                _ = try await Task.detached(priority: .userInitiated) { try CoreSetup.importLegacy(paths) }.value
                importedThisLaunch = true
            }
            let core = try await Task.detached(priority: .userInitiated) { try SummitCore(path: paths.db.path) }.value
            let backend = CoreBackend(core: core)
            self.backend = backend
            // --- Native services agent: phone sync / device sync in-process, in front of CoreBackend.
            let services = NativeServices(core: core, next: backend, dataDir: paths.db.deletingLastPathComponent())
            self.services = services
            api.install(local: services.routes)
            if !testMode {
                let liveNow = LiveActivityGate.shared.isActive
                if !liveNow { Task { await services.startIfOn() } }
            }
            // --- end Native services agent
            phase = .ready
        } catch {
            recovery = CoreRecovery(reason: .wontOpen("\(error)"), backups: CoreSetup.backups(paths), canImportOld: canImport)
            phase = .failed("\(error)")
            backups = listBackups()   // (offered on the failure screen)
            return
        }
        guard let core else { return }
        let workers = analysisWorkers, analyse = analysisEnabled, gate = liveGate
        Task.detached(priority: .utility) {
            let liveAtStart = await MainActor.run { LiveActivityGate.shared.isActive }
            if liveAtStart {
                gate.hold(core, defaultWatch: true, defaultAnalyse: analyse)
                return
            }
            // A forced scan after the import re-reads every file's tags and art once (~3 s); later launches only
            // look for changes. Then watch, and queue what isn't analysed yet.
            let full = fresh || (try? core.callRaw("settings.get", #"{"key": "needs_full_scan"}"#)).map { String(decoding: $0, as: UTF8.self).contains("true") } == true
            try? core.scan(force: full)
            if full { _ = try? core.callRaw("settings.set", #"{"key": "needs_full_scan", "value": null}"#) }
            gate.startWatching(core)   // [swperf] waits for the end of Live mode if that came back on first (after a crash)
            for _ in 0..<600 {
                if let p = try? core.scanProgress(), !p.running { break }
                try? await Task.sleep(for: .milliseconds(250))
            }
            let liveActive = await MainActor.run { LiveActivityGate.shared.isActive }
            if !liveActive {
                _ = try? core.callRaw("analysis.queue_missing")
            }
            if analyse { gate.startAnalysis(core, workers: workers) }
        }
        stagedBackup = CoreSetup.staged(paths)
        await refresh()
        // Delay cold-launch automatic backup by 120 s so launch/first-load never triggers disk storms (ADR-0014).
        backupTimer?.cancel()
        backupTimer = Task { [weak self] in
            try? await Task.sleep(for: .seconds(120))   // ADR-0014
            guard !Task.isCancelled else { return }
            self?.backupIfDue()
        }
        startPolling()
    }

    /// Another program has the file open (a second Summit): it is fine, nothing to restore.
    public var failedLocked: Bool {
        guard case .failed(let m) = phase else { return false }
        return m.localizedCaseInsensitiveContains("locked") || m.localizedCaseInsensitiveContains("busy")
    }

    public func startPolling() {
        pollTask?.cancel()
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(3))   // ADR-0014
                guard let self else { return }
                if LiveActivityGate.shared.isActive { continue }
                await self.refresh(light: true)
            }
        }
    }

    /// Re-read status (cheap) and, unless `light`, the report, folders, failures and backups.
    public func refresh(light: Bool = false) async {
        guard let backend else { return }
        let r = await Task.detached(priority: .utility) { () -> (CoreStatus?, [CoreWatchFolder], [String: Int]?) in
            (try? backend.core.status(), (try? backend.core.watchFolders()) ?? [],
             ((try? backend.json("ml.status")) as? [String: Any])?["counts"] as? [String: Int])
        }.value
        // [fixlib] Publish only changes: every Settings section reads these, an unchanged poll must not re-render.
        // [swshell] Compared as values: encoding both to JSON here ran on the main thread every 3 s.
        if r.0 != status {
            let known = status != nil, before = status?.analysis
            status = r.0
            if known, let a = r.0?.analysis, a.counts != before?.counts || a.current != before?.current { onAnalysisChanged?(backend.core) }
        }
        if r.1 != folders { folders = r.1 }
        if let ml = r.2, ml != mlCounts { mlCounts = ml }
        // A scan changed the library: reload it (new files, moved, missing).
        let scanAt = r.1.compactMap(\.lastScanAt).max()
        let n = r.0?.counts.tracks
        if let n, lastTrackCount != nil, (n != lastTrackCount || (scanAt != lastScanAt && (r.1.first?.lastScanStats.map { $0.new + $0.missing + $0.returned + $0.moved + $0.updated } ?? 0) > 0)) {
            onLibraryChanged?()
        }
        lastTrackCount = n
        lastScanAt = scanAt
        if light { return }
        let d = await Task.detached(priority: .utility) { () -> (Any?, Any?, Any?) in
            (try? backend.json("db.report"), try? backend.json("settings.get", ["key": "import_report"]),
             try? backend.json("analysis.failures", ["limit": 200]))
        }.value
        report = d.0 as? [String: Any] ?? [:]
        if let ir = d.1 as? [String: Any] {
            importedAt = (ir["at"] as? Double).map { Date(timeIntervalSince1970: $0) }
            let rep = ir["report"] as? [String: Any] ?? [:]
            importMS = rep["ms"] as? Int ?? 0
            importNotes = rep["notes"] as? [String] ?? []
            importRows = (rep["counts"] as? [[Any]] ?? []).compactMap { a in
                guard a.count == 3, let w = a[0] as? String else { return nil }
                return ImportRow(what: w, source: a[1] as? Int ?? 0, written: a[2] as? Int ?? 0)
            }
        }
        failures = (d.2 as? [[String: Any]] ?? []).map {
            Failure(id: "\($0["id"] as? String ?? "")-\($0["kind"] as? String ?? "")",
                    title: [$0["artist"] as? String, $0["title"] as? String].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " – "),
                    kind: $0["kind"] as? String ?? "", error: $0["error"] as? String ?? "", path: $0["path"] as? String ?? "")
        }
        backups = listBackups()
    }

    // MARK: actions (Settings › Library database)

    public func rescan(force: Bool = false) {
        guard let core else { return }
        Task.detached(priority: .utility) { try? core.scan(force: force) }
    }

    public var analysisRunning: Bool { status?.analysis.running ?? false }
    /// [fixlib] Sound-fingerprint counts (ml.status), refreshed with `status`.
    public private(set) var mlCounts: [String: Int] = [:]
    /// [fixlib] The analysis numbers every screen shows (top bar, Settings › Analysis, Sound features): one source.
    public var analysis: AnalysisSummary { AnalysisSummary(analysis: status?.analysis.counts ?? [:], ml: mlCounts) }

    public func setAnalysis(running: Bool) {
        guard let core else { return }
        let w = analysisWorkers, gate = liveGate
        Task.detached(priority: .utility) {
            gate.choseAnalysis(running)
            if running { _ = try? core.callRaw("analysis.queue_missing"); try? core.startAnalysis(workers: w) } else { try? core.stopAnalysis() }
        }
        Task { try? await Task.sleep(for: .milliseconds(300)); await refresh() }
    }

    /// Retry what failed.
    public func retryFailed() {
        guard let backend else { return }
        let ids = Set(failures.map { $0.id.split(separator: "-").first.map(String.init) ?? "" })
        Task.detached(priority: .utility) {
            var tids: [Int64] = []
            for u in ids { if let t = try? backend.core.track(uid: u) { tids.append(t.id) } }
            _ = try? backend.core.enqueueAnalysis(trackIDs: tids, force: true)
        }
    }

    // MARK: backups

    func listBackups() -> [URL] { paths.map { CoreSetup.backups($0).map(\.url) } ?? [] }

    /// The daily copies with their dates and sizes, newest first.
    public var backupCopies: [CoreBackup] { _ = backups; return paths.map(CoreSetup.backups) ?? [] }

    nonisolated(unsafe) static let dayFormat: DateFormatter = {
        let f = DateFormatter(); f.dateFormat = "yyyy-MM-dd"; f.locale = Locale(identifier: "en_US_POSIX"); return f
    }()

    /// One copy per day in backups/core (summit-core-YYYY-MM-DD.db), the newest `keepBackups` kept. Checked at
    /// launch and every few hours. Deferred automatically while live playback or Live Mode is active (ADR-0013).
    @ObservationIgnored public var shouldDeferBackup: (@MainActor () -> Bool)? = { LiveActivityGate.shared.isActive }
    @ObservationIgnored public var backupDeferInterval: Duration = .seconds(300)
    @ObservationIgnored public var backupPostCancelCooldown: TimeInterval = 3600
    @ObservationIgnored public var onBackupDeferred: (@MainActor () -> Void)?
    @ObservationIgnored public private(set) var backupDeferredPending = false
    @ObservationIgnored public private(set) var backupInFlight = false
    @ObservationIgnored public private(set) var backupCancelCount = 0
    @ObservationIgnored private var lastBackupCancelAt: Date?
    @ObservationIgnored private var backupSeq: UInt64 = 0
    @ObservationIgnored private var activeAutoBackupSeqs = Set<UInt64>()
    @ObservationIgnored private var cancelledAutoBackupSeq: UInt64 = 0

    public func backupIfDue(force: Bool = false) {
        guard let paths, let backend else { return }
        if !force, backupInFlight { return }
        if !force, let cancelledAt = lastBackupCancelAt,
           Date().timeIntervalSince(cancelledAt) < backupPostCancelCooldown {
            backupDeferredPending = true
            scheduleBackupRetry(after: backupDeferInterval)
            return
        }
        if !force, shouldDeferBackup?() == true {
            backupDeferredPending = true
            onBackupDeferred?()
            scheduleBackupRetry(after: backupDeferInterval)
            return
        }
        backupDeferredPending = false
        let seq: UInt64
        if force {
            seq = 0
        } else {
            backupSeq &+= 1
            seq = backupSeq
            activeAutoBackupSeqs.insert(seq)
            backupInFlight = true
        }
        Task.detached(priority: .background) { [weak self] in
            let err = CoreModel.backup(paths: paths, backend: backend, force: force, seq: seq)
            await self?.backupDone(seq: seq, err: err)
        }
        // [swshell] One next check: every call (each "Back up now" too) used to start another endless 6-hour chain.
        scheduleBackupRetry(after: .seconds(6 * 3600))
    }

    private func scheduleBackupRetry(after wait: Duration) {
        backupTimer?.cancel()
        backupTimer = Task { [weak self] in
            try? await Task.sleep(for: wait)   // ADR-0014
            guard !Task.isCancelled else { return }
            self?.backupIfDue()
        }
    }

    /// Abort any in-flight automatic backup when live activity begins (ADR-0013/0014).
    /// Manual `force: true` backups (`seq == 0`) are never interrupted.
    public func cancelInFlightBackupIfNeeded() {
        guard let targetSeq = activeAutoBackupSeqs.max(), let backend else { return }
        cancelledAutoBackupSeq = max(cancelledAutoBackupSeq, targetSeq)
        lastBackupCancelAt = Date()
        backupDeferredPending = true
        backupCancelCount += 1
        onBackupDeferred?()
        scheduleBackupRetry(after: backupDeferInterval)
        Task.detached(priority: .utility) {
            _ = try? backend.ok("db.backup.cancel", ["seq": targetSeq])
        }
    }

    public func runDeferredBackupIfNeeded() {
        guard backupDeferredPending else { return }
        backupIfDue(force: false)
    }
    @ObservationIgnored private(set) var backupTimer: Task<Void, Never>?   // (read by tests)

    private func backupDone(seq: UInt64, err: String?) {
        let wasCancelled = seq > 0 && seq <= cancelledAutoBackupSeq
        if seq > 0 {
            activeAutoBackupSeqs.remove(seq)
            backupInFlight = !activeAutoBackupSeqs.isEmpty
        }
        if !wasCancelled { lastBackupError = err }
        backups = listBackups()
    }

    private nonisolated static let backupLock = NSLock()
    nonisolated static func backup(paths: CorePaths, backend: CoreBackend, force: Bool, seq: UInt64 = 0, now: Date = Date()) -> String? {
        backupLock.lock(); defer { backupLock.unlock() }   // ("Back up now" during the daily one: they share a file)
        let fm = FileManager.default
        do {
            try fm.createDirectory(at: paths.backups, withIntermediateDirectories: true)
            let name = "summit-core-\(dayFormat.string(from: now)).db"
            let dst = paths.backups.appendingPathComponent(name)
            if force || !fm.fileExists(atPath: dst.path) {   // (today's copy stays until the new one is complete)
                let tmp = paths.backups.appendingPathComponent(name + ".part")
                for suffix in ["", "-wal", "-shm"] {
                    try? fm.removeItem(atPath: tmp.path + suffix)
                }
                var succeeded = false
                defer {
                    if !succeeded {
                        for suffix in ["", "-wal", "-shm"] {
                            try? fm.removeItem(atPath: tmp.path + suffix)
                        }
                    }
                }
                var params: [String: Any] = ["path": tmp.path]
                if seq > 0 { params["seq"] = seq }
                _ = try backend.ok("db.backup", params)
                if rename(tmp.path, dst.path) != 0 { throw CocoaError(.fileWriteUnknown) }
                succeeded = true
            }
            let all = ((try? fm.contentsOfDirectory(at: paths.backups, includingPropertiesForKeys: nil)) ?? [])
                .filter { $0.lastPathComponent.hasPrefix("summit-core-") && $0.pathExtension == "db" }
                .sorted { $0.lastPathComponent > $1.lastPathComponent }
            for old in all.dropFirst(paths.keepBackups) { try? fm.removeItem(at: old) }
            return nil
        } catch {
            return "\(error)"
        }
    }

    /// Stop background work (tests).
    public func stop() {
        pollTask?.cancel()
        backupTimer?.cancel()
        try? core?.stopAnalysis()
        try? core?.stopWatching()
    }
}
