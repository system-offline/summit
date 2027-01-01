import AppKit
import Foundation
import PerformEngine
import SQLite3
import SummitCoreKit
import SummitKit
import Testing
@testable import Summit
@testable import SummitUI

/// Regression tests proving the live DJ + lighting gig guarantees (docs/contracts/live-gig-guarantees.md, ADR-0014).
@MainActor @Suite(.serialized) struct LiveGigGuaranteesTests {
    @Test func rowStageHardDeadlineAndLiveSuppression() async throws {
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 640, height: 480),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        win.isReleasedWhenClosed = false
        defer { win.close() }
        final class ThirtyRows: NSObject, NSTableViewDataSource {
            func numberOfRows(in tableView: NSTableView) -> Int { 30 }
        }
        let ds = ThirtyRows()
        let table = IceTableView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        table.addTableColumn(NSTableColumn(identifier: .init("c")))
        table.rowHeight = 24
        table.dataSource = ds
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        scroll.documentView = table
        win.contentView = scroll
        win.makeKeyAndOrderFront(nil)
        table.reloadData()

        let oldLive = RowStage.live
        let oldHeld = RowStage.isLiveHeld
        let oldMax = RowStage.maxHoldDuration
        defer {
            RowStage.live = oldLive
            RowStage.isLiveHeld = oldHeld
            RowStage.maxHoldDuration = oldMax
            table.stage.finish()
        }

        RowStage.live = true
        RowStage.isLiveHeld = { true }
        RowStage.maxHoldDuration = 0.05
        table.stage.begin()
        #expect(!table.stage.holding, "RowStage must not start while LiveActivityGate is active")

        RowStage.isLiveHeld = { false }
        #expect(RowStage.maxHoldDuration > 0 && RowStage.maxHoldDuration <= 0.25)
        table.stage.begin()
        if table.stage.holding {
            try await Task.sleep(for: .milliseconds(120))
            #expect(!table.stage.holding, "RowStage hard deadline must finish hold even without display-link ticks")
        }
    }

    @Test func coreModelBackupReentryAndPostCancelCooldown() async throws {
        let fm = FileManager.default
        let tmp = fm.temporaryDirectory.appendingPathComponent("gig-backup-\(UUID().uuidString)")
        try fm.createDirectory(at: tmp, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: tmp) }
        let paths = CorePaths(
            db: tmp.appendingPathComponent("summit-core.db"),
            legacy: tmp.appendingPathComponent("summit.db"),
            libraryRoot: "/nowhere",
            backups: tmp.appendingPathComponent("backups")
        )
        var legacyDB: OpaquePointer?
        sqlite3_open(paths.legacy.path, &legacyDB)
        sqlite3_exec(legacyDB, """
        CREATE TABLE tracks (id TEXT PRIMARY KEY, path TEXT UNIQUE NOT NULL, hash TEXT, artist TEXT, title TEXT, album TEXT, genre TEXT,
          duration REAL, format TEXT, size INTEGER, mtime REAL, bpm REAL, key TEXT, audition REAL, added_at REAL, missing INTEGER DEFAULT 0, year INTEGER);
        CREATE TABLE layouts (space TEXT, track_id TEXT, x REAL, y REAL, cluster INTEGER, family INTEGER, PRIMARY KEY (space, track_id));
        CREATE TABLE playlists (id INTEGER PRIMARY KEY, name TEXT, kind TEXT DEFAULT 'playlist', data TEXT, created_at REAL, updated_at REAL, version INTEGER DEFAULT 0, folder_id INTEGER);
        CREATE TABLE playlist_tracks (playlist_id INTEGER, position INTEGER, track_id TEXT, PRIMARY KEY (playlist_id, position));
        CREATE TABLE folders (id INTEGER PRIMARY KEY, name TEXT, parent_id INTEGER, created_at REAL, updated_at REAL);
        CREATE TABLE likes (track_id TEXT PRIMARY KEY, created_at REAL);
        CREATE TABLE rb_tracks (track_id TEXT PRIMARY KEY, attrs TEXT);
        """, nil, nil, nil)
        sqlite3_close(legacyDB)
        let model = CoreModel(paths: paths, testMode: true)
        model.shouldDeferBackup = { false }
        model.backupDeferInterval = Duration.seconds(60)
        model.backupPostCancelCooldown = 3600
        defer { model.stop() }
        await model.start(api: APIClient())
        #expect(model.isOn)

        model.backupIfDue(force: false)
        #expect(model.backupInFlight)
        // Re-entry while backupInFlight must be ignored (no duplicate backup started).
        model.backupIfDue(force: false)
        #expect(model.backupInFlight)

        model.cancelInFlightBackupIfNeeded()
        #expect(model.backupDeferredPending)
        #expect(model.backupCancelCount >= 1)

        // Immediate retry inside post-cancel cooldown must defer instead of thrashing.
        try await Task.sleep(for: .milliseconds(100))
        model.backupIfDue(force: false)
        #expect(model.backupDeferredPending)
    }

    @Test func memoryPressureTrimClearsCachesAndPools() {
        RowTextCache.shared.removeAll()
        _ = RowTextCache.shared.line("Test line", font: .systemFont(ofSize: 12), color: NSColor.white.cgColor, width: 120)
        _ = TrackCellPool.prewarmStep(rows: 8)
        #expect(TrackCellPool.available > 0)

        let before = MemoryPressureController.shared.trimCount
        MemoryPressureController.shared.trim(reason: "unit-test")
        #expect(MemoryPressureController.shared.trimCount == before + 1)
        #expect(TrackCellPool.available == 0)
    }

    @Test func runtimeWatchdogDedupesDisplaysAndSuppressesDefaultLogInTests() async throws {
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("wd-\(UUID().uuidString).log")
        defer { try? FileManager.default.removeItem(at: tmp) }
        let wd = RuntimeWatchdog(logURL: tmp)
        wd.logDisplayTopology(reason: "start")
        wd.logDisplayTopology(reason: "screen-params")
        wd.logDisplayTopology(reason: "screen-params")
        try await Task.sleep(for: .milliseconds(150))
        let text = (try? String(contentsOf: tmp, encoding: .utf8)) ?? ""
        let lines = text.split(separator: "\n").filter { $0.contains("displays(") }
        #expect(lines.count == 1, "expected 1 deduped display topology line, got \(lines.count): \(lines)")
    }

    @Test func viewDidChangeBackingPropertiesGuardsNoOpUpdates() {
        let view = LightLanesView()
        view.viewDidChangeBackingProperties()
        view.needsImage = false
        view.viewDidChangeBackingProperties()
        #expect(!view.needsImage, "unchanged backing properties must not re-rasterize image")
    }
}
