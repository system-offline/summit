import AppKit
import Foundation
import ObjectiveC
import SummitUI
import SummitObjC
import PerformEngine
@testable import Summit

/// Process-wide test environment: null audio output, scratch lighting / controllers / session folders, a timer-driven
/// frame driver (the hidden test window has no display link). Never the user's data.
enum UIQAEnv {
    /// [int] Silent runs: `Beep.play` only counts here, and AppKit's own beep for an unhandled key
    /// (`-[NSResponder noResponderFor:]` → NSBeep: Tab / Esc / typed keys nothing takes) is replaced, process-wide, by a
    /// counted no-op. Tests report `Beep.count` (above 0 = an "invalid action" in a scenario).
    @MainActor static func silenceBeeps() {
        Beep.silent = true
        let sel = NSSelectorFromString("noResponderFor:")
        guard let m = class_getInstanceMethod(NSResponder.self, sel) else { return }
        let block: @convention(block) (NSResponder, Selector) -> Void = { r, action in
            Beep.record("no responder for \(NSStringFromSelector(action)) (\(type(of: r)))")
        }
        method_setImplementation(m, imp_implementationWithBlock(block))
        SummitSilenceSounds()   // -[NSSound play] → counted no-op
        // Every test process says how many sounds it silenced, and where (a sound = an "invalid action" worth a look).
        atexit {
            let sites = SummitSilencedSoundSites()
            print("uiqa: sounds (silenced) \(Beep.count + SummitSilencedSoundCount()): beeps \(Beep.count), NSSound \(SummitSilencedSoundCount())"
                  + Beep.log.prefix(20).map { "\n  beep: " + $0 }.joined() + sites.prefix(10).map { "\n  " + $0 }.joined())
        }
    }
    /// [int] "load avg 1/5/15 min x / y / z (N cores)": printed in every UIQA log and ZeroLag summary / report header, so a
    /// run on a loaded machine (other agents' builds) reads as such.
    static var load: String {
        var l = [Double](repeating: 0, count: 3); getloadavg(&l, 3)
        return String(format: "load avg %.1f / %.1f / %.1f (%d cores)", l[0], l[1], l[2], ProcessInfo.processInfo.activeProcessorCount)
    }
    nonisolated(unsafe) private static var done = false
    @MainActor static func setUp() {
        guard !done else { return }
        done = true
        Prewarm.enabled = false   // [int] on in the app; tests that measure as the app runs turn it on
        UIQAMenuWatchdog.install()   // [int] a menu that tracks with no change for 2 s is cancelled (no test hangs in a menu)
        silenceBeeps()   // [int] hidden test windows must not play the "invalid" sound on the user's Mac
        print("uiqa: start, \(load)")   // [int] noisy (loaded-machine) runs are visible in every log
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("summit-uiqa-\(getpid())", isDirectory: true)
        for sub in ["lighting", "controllers", "rec"] {
            try? FileManager.default.createDirectory(at: dir.appendingPathComponent(sub), withIntermediateDirectories: true)
        }
        setenv("SUMMIT_PERFORM_OUTPUT", "null", 1)
        setenv("SUMMIT_PERFORM_VOLUME", "0", 1)
        // A read-only copy of the rig (venues) so the stage and other suites that read the venue still find it.
        // The real home for read-only inputs (uiqa.sh sets SUMMIT_REAL_HOME; never write there).
        let home = ProcessInfo.processInfo.environment["SUMMIT_REAL_HOME"].map { URL(fileURLWithPath: $0) } ?? FileManager.default.homeDirectoryForCurrentUser
        let realVenues = home.appendingPathComponent("summit/data/lighting/venues")
        if FileManager.default.fileExists(atPath: realVenues.path) {
            try? FileManager.default.copyItem(at: realVenues, to: dir.appendingPathComponent("lighting/venues"))
        }
        if ProcessInfo.processInfo.environment["SUMMIT_LIGHTING_DIR"] == nil {
            setenv("SUMMIT_LIGHTING_DIR", dir.appendingPathComponent("lighting").path, 1)
        }
        setenv("SUMMIT_CONTROLLERS_DIR", dir.appendingPathComponent("controllers").path, 1)
        setenv("SUMMIT_SESSION_FILE", dir.appendingPathComponent("session.json").path, 1)
        setenv("SUMMIT_CORE_ANALYSIS", "0", 1)
        FrameDriver.useTimer = true
    }
}

import SummitKit

/// A small library (fake ids, no files) so screens render their loaded state without a database.
enum UIQALibrary {
    static func payload(count: Int = 40) throws -> LibraryPayload {
        let tracks = (0..<count).map { i in
            #"{"id":"t\#(i)","artist":"Artist \#(i % 7)","title":"Test track \#(i) with a fairly long title","album":"Album","dur":\#(180 + i),"ext":"wav","bpm":\#(120 + i % 10),"key":"\#(1 + i % 12)A","audition":60,"liked":\#(i % 5 == 0),"added":1792302055,"no":null}"#
        }.joined(separator: ",")
        let json = #"{"tracks":[\#(tracks)],"spaces":{},"clusters":{},"families":{},"spaceList":[],"defaultSpace":"","playlists":[],"folders":[],"liked":[],"rbPlaylists":[],"rekordbox":{}}"#
        return try JSONDecoder().decode(LibraryPayload.self, from: Data(json.utf8))
    }
}
