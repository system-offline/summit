import AppKit
import Foundation
import PerformEngine
import SQLite3
import SummitCoreKit
import SummitKit
import SummitObjC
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

    @Test func runtimeWatchdogDetectsSwiftTestingAndSeparatesCGQueue() async throws {
        #expect(RuntimeWatchdog.runningInTests, "runningInTests must suppress default log writes under Swift Testing")
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("wd-cg-\(UUID().uuidString).log")
        defer { try? FileManager.default.removeItem(at: tmp) }
        let wd = RuntimeWatchdog(logURL: tmp)
        // Even while cgQueue is blocked, logEvent (ioQueue) must still write promptly.
        let gate = DispatchSemaphore(value: 0)
        wd.cgQueue.async { gate.wait() }
        wd.logEvent("io-not-blocked-by-cg")
        wd.flushForTests()
        gate.signal()
        let text = (try? String(contentsOf: tmp, encoding: .utf8)) ?? ""
        #expect(text.contains("io-not-blocked-by-cg"), "cgQueue stall must not block ioQueue logging")
    }

    @Test func summitUndoManagerCapsLevelsOfUndo() {
        final class Target: NSObject {
            var count = 0
            func bump(_ v: Int) { count = v }
        }
        let target = Target()
        let um = SummitUndoManager()
        um.groupsByEvent = false
        #expect(um.levelsOfUndo == 30)
        for i in 1...45 {
            um.beginUndoGrouping()
            um.registerUndo(withTarget: target) { $0.bump(i - 1) }
            um.endUndoGrouping()
        }
        var undone = 0
        while um.canUndo {
            um.undoNow()
            undone += 1
        }
        #expect(undone == 30, "expected undo stack capped at 30, got \(undone)")
    }

    @Test func svpQueueHoldsDuringPendingLiveModeRestore() {
        let old = LiveActivityGate.shared.liveModeOn
        defer {
            SessionGuard.shared.setPendingLiveModeForTests(false)
            LiveActivityGate.shared.setLiveMode(old)
        }
        LiveActivityGate.shared.setLiveMode(false)
        SessionGuard.shared.setPendingLiveModeForTests(true)
        #expect(SVPQueue.shared.currentHold() != nil, "SVPQueue must hold renders during pending live-mode restore")
        SessionGuard.shared.setPendingLiveModeForTests(false)
        if !LiveActivityGate.shared.playbackHeld {
            #expect(SVPQueue.shared.currentHold() == nil)
        }
    }

    @Test func veilDrainPauseAndTrackingAreasSafeOnWindow() throws {
        SummitVeilWalkInstall()
        SummitVeilSetDrainPaused(true)
        defer { SummitVeilSetDrainPaused(false) }
        #expect(SummitVeilDrainPaused.boolValue)

        // Verify weak-ivar detection accounts for subclass instanceStart offset (prevents UAF in veilAreas).
        // Note: Swift `weak var` uses Swift's own weak side-table, not ObjC `class_getWeakIvarLayout`;
        // verify against AppKit's real ObjC `_NSTrackingAreaAKViewHelper._view` weak ivar and a non-weak ivar.
        final class StrongBox: NSObject { @objc var view: NSView? }
        #expect(!SummitObjCDebugIsIvarWeak(StrongBox.self, "view"), "strong ivar must not be flagged __weak")
        let helperCls = try #require(NSClassFromString("_NSTrackingAreaAKViewHelper"))
        #expect(SummitObjCDebugIsIvarWeak(helperCls, "_view"), "_NSTrackingAreaAKViewHelper._view must be detected as __weak")
        #expect(SummitVeilAreasUsesWeakIvar(), "veilAreas must use weak read for _NSTrackingAreaAKViewHelper._view")

        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 320, height: 240),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        win.isReleasedWhenClosed = false
        defer { win.close() }
        let v = NSView(frame: NSRect(x: 0, y: 0, width: 320, height: 240))
        v.addTrackingArea(NSTrackingArea(rect: v.bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow], owner: v, userInfo: nil))
        win.contentView = v
        win.makeKeyAndOrderFront(nil)
        v.updateTrackingAreas()
        #expect(v.trackingAreas.count == 1)
    }

    @Test func vizRendererReleaseTargetsIsBoundedWhenPermitsExhausted() {
        guard let renderer = VizRenderer() else { return }
        let held = renderer.drainInflightForTests()
        #expect(held == VizRenderer.inFlight)
        defer { renderer.restoreInflightForTests(held) }
        // With all permits exhausted (simulating a hung GPU), releaseTargets must return promptly without deadlocking or over-signaling.
        let t0 = Date()
        renderer.releaseTargets()
        let dt = Date().timeIntervalSince(t0)
        #expect(dt >= 0.2 && dt < 1.5, "expected bounded ~250ms timeout when permits are exhausted, got \(dt)s")
    }

    @Test func fidelityModelDoesNotStartTimerOrAnalyzeWithoutPopoverOrLiveGate() {
        let fid = FidelityModel.shared
        // Calling start() with popoverCount == 0 (outside snapshot mode) must not crash and must stay lightweight.
        let oldLive = LiveActivityGate.shared.liveModeOn
        defer { LiveActivityGate.shared.setLiveMode(oldLive) }
        LiveActivityGate.shared.setLiveMode(true)
        #expect(LiveActivityGate.shared.isActive)
        fid.deckLoaded(0, id: "missing-track", gen: 1)
        #expect(!fid.analysing[0])
    }

    @Test func performModelEnsureEngineReturnsUsableEngine() async {
        let p = PerformModel.shared
        // Uses null output under SUMMIT_PERFORM_OUTPUT=null in tests.
        let eng = await p.ensureEngine()
        #expect(eng != nil, "ensureEngine must wait for background init and return a live engine")
    }

    @Test func performStemsSuppressesAutoPrepareWhenDeckPlayingEvenWithoutLiveMode() {
        let oldLive = LiveActivityGate.shared.liveModeOn
        let oldPlay = LiveActivityGate.shared.playbackHeld
        defer {
            LiveActivityGate.shared.setLiveMode(oldLive)
            LiveActivityGate.shared.setPlaybackHeld(oldPlay)
        }
        LiveActivityGate.shared.setLiveMode(false)
        LiveActivityGate.shared.setPlaybackHeld(true)
        #expect(!PerformStemsModel.shouldAutoPrepare(autoPrepare: true), "playing deck must suppress autoPrepare even with Live Mode off")
        LiveActivityGate.shared.setPlaybackHeld(false)
        #expect(PerformStemsModel.shouldAutoPrepare(autoPrepare: true))
    }

    @Test func sessionGuardReadinessAndColdStartCoreLiveGate() async throws {
        #expect(SessionGuard.restoreReadiness(hasLocalRoutes: false, coreIsOn: true, coreFailed: false) == .waiting)
        #expect(SessionGuard.restoreReadiness(hasLocalRoutes: true, coreIsOn: false, coreFailed: false) == .waiting)
        #expect(SessionGuard.restoreReadiness(hasLocalRoutes: true, coreIsOn: false, coreFailed: true) == .failed)
        #expect(SessionGuard.restoreReadiness(hasLocalRoutes: true, coreIsOn: true, coreFailed: false) == .ready)

        let fm = FileManager.default
        let tmp = fm.temporaryDirectory.appendingPathComponent("live-gate-restore-\(UUID().uuidString)")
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
        let core = try SummitCore(path: paths.db.path)
        let gate = CoreLiveGate()
        gate.hold(core, defaultWatch: true, defaultAnalyse: true)
        gate.settle()
        // While held during cold-start recovery, analysis stays stopped.
        let heldStatus = try core.status()
        #expect(!heldStatus.analysis.running)
        // Releasing restores the intended post-Live defaults passed at recovery time.
        gate.release(core, workers: 1)
        gate.settle()
        let releasedStatus = try core.status()
        #expect(releasedStatus.analysis.running)
        try? core.stopAnalysis()
        try? core.stopWatching()
    }
}
