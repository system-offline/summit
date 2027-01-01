import AppKit
import Foundation
import PerformEngine
import SQLite3
import SummitCoreKit
import SummitKit
import Testing
@testable import Summit

@MainActor
@Suite struct CompositorStabilityTests {
    @Test func vizDrawableSizeCaps4KAndPreservesAspect() {
        let uhd = VizStageView.cappedDrawableSize(bounds: CGSize(width: 1920, height: 1080), scale: 2)
        #expect(uhd.width * uhd.height <= CGFloat(VizStageView.maxLivePixels))
        #expect(abs((uhd.width / uhd.height) - (16.0 / 9.0)) < 0.01)

        let tv = VizStageView.cappedDrawableSize(bounds: CGSize(width: 3840, height: 2083), scale: 1)
        #expect(tv.width * tv.height <= CGFloat(VizStageView.maxLivePixels))
        #expect(abs((tv.width / tv.height) - (3840.0 / 2083.0)) < 0.01)

        let fhd = VizStageView.cappedDrawableSize(bounds: CGSize(width: 1920, height: 1080), scale: 1)
        #expect(fhd == CGSize(width: 1920, height: 1080))

        let small = VizStageView.cappedDrawableSize(bounds: CGSize(width: 800, height: 600), scale: 1)
        #expect(small == CGSize(width: 800, height: 600))

        let zero = VizStageView.cappedDrawableSize(bounds: .zero, scale: 2)
        #expect(zero == CGSize(width: 1, height: 1))
    }

    @Test func lightRigStripSkipsUnchangedCellMutations() {
        let strip = LightRigStripView(frame: NSRect(x: 0, y: 0, width: 320, height: 24))
        var fixtures = (0..<4).map { i -> LightFixture in
            var f = LightFixture()
            f.r = UInt8(50 * i)
            f.g = 120
            f.b = 200
            f.intensity = 1.0
            return f
        }
        strip.drawFixturesForTests(fixtures, force: false)
        let afterFirst = strip.layerMutations
        #expect(afterFirst > 0)

        // Identical non-forced draw mutates zero layers.
        strip.drawFixturesForTests(fixtures, force: false)
        #expect(strip.layerMutations == afterFirst)

        // Bounds change recomputes geometry without rewriting unchanged colors.
        strip.frame = NSRect(x: 0, y: 0, width: 400, height: 24)
        strip.drawFixturesForTests(fixtures, force: false)
        let afterResize = strip.layerMutations
        #expect(afterResize == afterFirst + fixtures.count)

        // Color change on one fixture mutates exactly that one layer.
        fixtures[2].r = 255
        strip.drawFixturesForTests(fixtures, force: false)
        #expect(strip.layerMutations == afterResize + 1)
    }

    @Test func liveModeExitClearsIsOnBeforeRunningDeferredBackup() async throws {
        let fm = FileManager.default
        let tmp = fm.temporaryDirectory.appendingPathComponent("summit-livemode-backup-\(UUID().uuidString)")
        try fm.createDirectory(at: tmp, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: tmp) }

        let paths = CorePaths(
            db: tmp.appendingPathComponent("summit-core.db"),
            legacy: tmp.appendingPathComponent("summit.db"),
            libraryRoot: "/nowhere",
            backups: tmp.appendingPathComponent("backups")
        )
        Self.makeMinimalLegacyDB(at: paths.legacy.path)
        let model = CoreModel(paths: paths, testMode: true)
        let live = LiveMode.shared
        let prevCore = live.core
        let prevOn = live.isOn
        let prevHold = PerformBackgroundHold.shared.held
        defer {
            live.set(prevOn, announce: false)
            live.attach(core: prevCore, toasts: nil)
            if !prevHold { PerformBackgroundHold.shared.resetForTests() }
            model.stop()
        }

        PerformBackgroundHold.shared.resetForTests()
        live.attach(core: model, toasts: nil)
        model.shouldDeferBackup = { PerformBackgroundHold.shared.held || LiveMode.shared.isOn }
        model.backupDeferInterval = .seconds(60)
        await model.start(api: APIClient())
        #expect(model.isOn)

        live.set(true, announce: false)
        model.backupIfDue(force: false)
        #expect(model.backupDeferredPending)

        // Exiting Live Mode must clear isOn before runDeferredBackupIfNeeded runs.
        live.set(false, announce: false)
        #expect(!live.isOn)
        #expect(!model.backupDeferredPending)
    }

    @Test func backupIfDueDefersWhilePlayingAndRunsWhenCleared() async throws {
        let fm = FileManager.default
        let tmp = fm.temporaryDirectory.appendingPathComponent("summit-backup-gate-\(UUID().uuidString)")
        try fm.createDirectory(at: tmp, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: tmp) }

        let paths = CorePaths(
            db: tmp.appendingPathComponent("summit-core.db"),
            legacy: tmp.appendingPathComponent("summit.db"),
            libraryRoot: "/nowhere",
            backups: tmp.appendingPathComponent("backups")
        )
        Self.makeMinimalLegacyDB(at: paths.legacy.path)
        let model = CoreModel(paths: paths, testMode: true)
        defer { model.stop() }

        var deferrals = 0
        var blocked = true
        model.shouldDeferBackup = { blocked }
        model.backupDeferInterval = .seconds(60)
        model.onBackupDeferred = { deferrals += 1 }
        await model.start(api: APIClient())
        #expect(model.isOn)

        // Deferred when blocked and force == false.
        model.backupIfDue(force: false)
        #expect(model.backupDeferredPending)
        #expect(deferrals >= 1)
        let countBefore = model.backupCopies.count

        // Manual force == true bypasses the live-set deferral.
        model.backupIfDue(force: true)
        #expect(!model.backupDeferredPending)
        for _ in 0..<80 where model.backupCopies.isEmpty {
            try await Task.sleep(for: .milliseconds(50))
        }
        #expect(model.backupCopies.count >= max(1, countBefore))

        // Re-arm deferred flag and verify runDeferredBackupIfNeeded clears it once unblocked.
        let deferralsBefore = deferrals
        model.backupIfDue(force: false)
        #expect(model.backupDeferredPending)
        #expect(deferrals == deferralsBefore + 1)
        blocked = false
        model.runDeferredBackupIfNeeded()
        #expect(!model.backupDeferredPending)
    }

    private static func makeMinimalLegacyDB(at path: String) {
        var db: OpaquePointer?
        sqlite3_open(path, &db)
        defer { sqlite3_close(db) }
        let sql = """
        CREATE TABLE tracks (id TEXT PRIMARY KEY, path TEXT UNIQUE NOT NULL, hash TEXT, artist TEXT, title TEXT, album TEXT, genre TEXT,
          duration REAL, format TEXT, size INTEGER, mtime REAL, bpm REAL, key TEXT, audition REAL, added_at REAL, missing INTEGER DEFAULT 0, year INTEGER);
        CREATE TABLE layouts (space TEXT, track_id TEXT, x REAL, y REAL, cluster INTEGER, family INTEGER, PRIMARY KEY (space, track_id));
        CREATE TABLE playlists (id INTEGER PRIMARY KEY, name TEXT, kind TEXT DEFAULT 'playlist', data TEXT, created_at REAL, updated_at REAL, version INTEGER DEFAULT 0, folder_id INTEGER);
        CREATE TABLE playlist_tracks (playlist_id INTEGER, position INTEGER, track_id TEXT, PRIMARY KEY (playlist_id, position));
        CREATE TABLE folders (id INTEGER PRIMARY KEY, name TEXT, parent_id INTEGER, created_at REAL, updated_at REAL);
        CREATE TABLE likes (track_id TEXT PRIMARY KEY, created_at REAL);
        CREATE TABLE rb_tracks (track_id TEXT PRIMARY KEY, attrs TEXT);
        """
        sqlite3_exec(db, sql, nil, nil, nil)
    }

    @Test func runtimeWatchdogLogsStallRecoveryDisplayLinkDrawableAndMemory() throws {
        let fm = FileManager.default
        let logURL = fm.temporaryDirectory
            .appendingPathComponent("summit-watchdog-test-\(UUID().uuidString)")
            .appendingPathComponent("Summit-diag.log")
        defer { try? fm.removeItem(at: logURL.deletingLastPathComponent()) }

        let wd = RuntimeWatchdog(logURL: logURL, stallThresholdMs: 500, pollIntervalMs: 50, displayLinkStallSec: 2.0, memoryPollIntervalSec: 30.0)

        // 1. Main-thread stall and recovery.
        let seq = wd.beginSyntheticPingForTests(sentAt: 100.0)
        wd.pollOnce(now: 100.7, dispatchPing: false)
        wd.ackPing(seq: seq, sentAt: 100.0, now: 101.2)

        // 2. Display-link stall while visible + playing, then recovery.
        wd.notePerformFrame(playing: true, visible: true, now: 200.0)
        wd.pollOnce(now: 202.5, dispatchPing: false)
        wd.notePerformFrame(playing: true, visible: true, now: 203.1)

        // 3. Viz slow encode & active display-link stall across multiple view IDs.
        wd.noteVizActive(true, id: 1, now: 300.0)
        wd.noteVizActive(true, id: 2, now: 300.0)
        wd.noteVizActive(false, id: 2, now: 300.05)   // removing view 2 must not clear view 1
        wd.noteVizFrame(encodeMs: 75.0, id: 1, now: 300.1)
        wd.pollOnce(now: 303.0, dispatchPing: false)
        wd.noteVizFrame(encodeMs: 5.0, id: 1, now: 303.2)

        // 4. Wave drawable nil streak and slow wait.
        for i in 0..<5 { wd.noteWaveDrawableNil(now: 400.0 + Double(i) * 0.01) }
        wd.noteWaveDrawable(waitMs: 80.0, now: 403.0)

        // 5. Memory watermark crossing.
        wd.recordMemorySample(physMB: 1200, peakMB: 1200)   // below 1536 MB baseline: silent
        wd.recordMemorySample(physMB: 1536, peakMB: 1536)   // at baseline: silent (strictly > 1536)
        wd.recordMemorySample(physMB: 2100, peakMB: 2200)   // bucket 2: logged
        wd.recordMemorySample(physMB: 2200, peakMB: 2200)   // same bucket: silent
        wd.recordMemorySample(physMB: 1024, peakMB: 2200)   // dropped back to bucket 0: logged

        wd.flushForTests()
        let text = try String(contentsOf: logURL, encoding: .utf8)
        #expect(text.contains("watchdog main-thread stall elapsed=700ms"))
        #expect(text.contains("watchdog main-thread recovered after 1200ms"))
        #expect(text.contains("watchdog perform display-link stalled elapsed=2500ms while visible and playing"))
        #expect(text.contains("watchdog perform display-link recovered after 3100ms"))
        #expect(text.contains("watchdog viz slow encode=75ms"))
        #expect(text.contains("watchdog viz display-link stalled elapsed=2900ms while active"))
        #expect(text.contains("watchdog viz display-link recovered after 3100ms"))
        #expect(text.contains("watchdog wave drawable nil streak=5"))
        #expect(text.contains("watchdog wave drawable wait=80ms"))
        #expect(text.contains("watchdog memory phys_mb=2100 peak_mb=2200"))
        #expect(text.contains("watchdog memory phys_mb=1024 peak_mb=2200"))
        #expect(!text.contains("phys_mb=1200"))
        #expect(!text.contains("phys_mb=1536"))
    }

    @Test func shellWindowsFullScreenAgainCompatibility() {
        let s = ShellWindowState(kind: .visualizer, param: nil, frame: nil, display: 7, displayName: "TV", fullScreen: true)
        #expect(ShellWindows.fullScreenAgain(s, displays: [1, 7]))
        #expect(!ShellWindows.fullScreenAgain(s, displays: [1]))
    }
}
