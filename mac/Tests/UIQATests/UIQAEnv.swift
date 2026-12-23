import AppKit
import CoreAudio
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
            // AppKit beeps only for an unhandled keyDown: count that one (mouseMoved / keyUp reaching the window are silent).
            if action == #selector(NSResponder.keyDown(with:)) { Beep.record("no responder for \(NSStringFromSelector(action)) (\(type(of: r)))") }
        }
        method_setImplementation(m, imp_implementationWithBlock(block))
        silenceKeysWithoutKeyWindow()
        SummitSilenceSounds()   // -[NSSound play] → counted no-op
        // Every test process says how many sounds it silenced, and where (a sound = an "invalid action" worth a look).
        atexit {
            print("uiqa: audio hardware used: \(UIQAEnv.AudioWatch.used ? "yes (first at \(UIQAEnv.AudioWatch.firstAt))" : "no")")
            let sites = SummitSilencedSoundSites()
            print("uiqa: sounds (silenced) \(Beep.count + SummitSilencedSoundCount()): beeps \(Beep.count), NSSound \(SummitSilencedSoundCount())"
                  + Beep.log.prefix(20).map { "\n  beep: " + $0 }.joined() + sites.prefix(10).map { "\n  " + $0 }.joined())
        }
    }
    /// [r31] `-[NSApplication sendEvent:]` itself calls NSBeep for a key press while the app has no key window, and the
    /// hidden test window never is one: every typed key played the Mac's alert sound (and cost ~0.2 ms of IPC). Such
    /// keys go to the app's local event monitors (Esc, typed shortcuts) and then their window, as sendEvent does;
    /// ⌘ keys keep the app's path (menu key equivalents).
    @MainActor private static func silenceKeysWithoutKeyWindow() {
        let sel = #selector(NSApplication.sendEvent(_:))
        guard let m = class_getInstanceMethod(NSApplication.self, sel) else { return }
        KeyMonitors.install()
        typealias Send = @convention(c) (NSApplication, Selector, NSEvent) -> Void
        let original = unsafeBitCast(method_getImplementation(m), to: Send.self)
        let block: @convention(block) (NSApplication, NSEvent) -> Void = { app, e in
            if e.type == .keyDown, app.keyWindow == nil, !e.modifierFlags.contains(.command) {
                guard let e = KeyMonitors.pass(e) else { return }
                if let w = e.window { w.sendEvent(e) } else { Beep.record("key without a window") }
            } else { original(app, sel, e) }
        }
        method_setImplementation(m, imp_implementationWithBlock(block))
    }
    /// The key monitors the app adds (`NSEvent.addLocalMonitorForEvents`), so keys kept from `sendEvent` still meet them.
    @MainActor private enum KeyMonitors {
        typealias Handler = @convention(block) (NSEvent) -> NSEvent?
        static var all: [(token: AnyObject, handler: Handler)] = []
        static func pass(_ e: NSEvent) -> NSEvent? {
            var e = e
            for m in all { guard let next = m.handler(e) else { return nil }; e = next }
            return e
        }
        static func install() {
            let add = NSSelectorFromString("addLocalMonitorForEventsMatchingMask:handler:"), remove = NSSelectorFromString("removeMonitor:")
            guard let a = class_getClassMethod(NSEvent.self, add), let r = class_getClassMethod(NSEvent.self, remove) else { return }
            typealias Add = @convention(c) (AnyObject, Selector, UInt64, Handler) -> AnyObject?
            typealias Remove = @convention(c) (AnyObject, Selector, AnyObject) -> Void
            let add0 = unsafeBitCast(method_getImplementation(a), to: Add.self), remove0 = unsafeBitCast(method_getImplementation(r), to: Remove.self)
            let addBlock: @convention(block) (AnyObject, UInt64, @escaping Handler) -> AnyObject? = { c, mask, h in
                let t = add0(c, add, mask, h)
                if let t, mask & NSEvent.EventTypeMask.keyDown.rawValue != 0 { MainActor.assumeIsolated { all.append((t, h)) } }
                return t
            }
            let removeBlock: @convention(block) (AnyObject, AnyObject) -> Void = { c, t in
                MainActor.assumeIsolated { all.removeAll { $0.token === t } }
                remove0(c, remove, t)
            }
            method_setImplementation(a, imp_implementationWithBlock(addBlock))
            method_setImplementation(r, imp_implementationWithBlock(removeBlock))
        }
    }
    /// [int] Whether this test process ever had the audio hardware running for output (CoreAudio's own process object,
    /// kAudioProcessPropertyIsRunningOutput), sampled every 100 ms from setUp on. UI QA must never start it: a device
    /// starting or stopping pops on the user's speakers. SilentRunTests fails when it did; every run prints the answer.
    final class AudioWatch: @unchecked Sendable {
        nonisolated(unsafe) static var used = false
        nonisolated(unsafe) static var firstAt = ""
        nonisolated(unsafe) private static var timer: DispatchSourceTimer?
        static func start() {
            guard timer == nil else { return }
            let t = DispatchSource.makeTimerSource(queue: DispatchQueue(label: "uiqa.audiowatch"))
            t.schedule(deadline: .now(), repeating: .milliseconds(100))
            t.setEventHandler {
                guard !used, isRunningOutput() else { return }
                used = true
                firstAt = ISO8601DateFormatter().string(from: Date())
                // As it happens (a killed run never reaches the exit summary).
                FileHandle.standardError.write(Data("uiqa: AUDIO HARDWARE STARTED by this test process at \(firstAt)\n".utf8))
            }
            t.resume(); timer = t
        }
        /// Whether this process has the audio hardware running for output right now.
        static func isRunningOutput() -> Bool {
            var pid = getpid()
            var obj = AudioObjectID(kAudioObjectUnknown)
            var size = UInt32(MemoryLayout<AudioObjectID>.size)
            var addr = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyTranslatePIDToProcessObject,
                                                  mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
            guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &addr, UInt32(MemoryLayout<pid_t>.size), &pid, &size, &obj) == noErr,
                  obj != kAudioObjectUnknown else { return false }
            var running: UInt32 = 0
            size = UInt32(MemoryLayout<UInt32>.size)
            addr.mSelector = kAudioProcessPropertyIsRunningOutput
            guard AudioObjectGetPropertyData(obj, &addr, 0, nil, &size, &running) == noErr else { return false }
            return running != 0
        }
    }
    /// [int] "load avg 1/5/15 min x / y / z (N cores)": printed in every UIQA log and ZeroLag summary / report header, so a
    /// run on a loaded machine (other agents' builds) reads as such.
    static var load: String {
        var l = [Double](repeating: 0, count: 3); getloadavg(&l, 3)
        return String(format: "load avg %.1f / %.1f / %.1f (%d cores)", l[0], l[1], l[2], ProcessInfo.processInfo.activeProcessorCount)
    }
    /// [sw-bugs] `uiqa.sh --app-path` and the release check's `app` shard: suites run the way the app does. Idle builds of
    /// the screens not visited yet, Perform's rows computed off main, the engine made in the background, toasts and menus
    /// warmed at idle. Everywhere else `Prewarm` is off, and bugs that need it (a hidden screen taking the controller)
    /// were invisible. Audio stays null.
    static let appPath = ProcessInfo.processInfo.environment["SUMMIT_UIQA_APP"] == "1"
    nonisolated(unsafe) private static var done = false
    @MainActor static func setUp() {
        guard !done else { return }
        done = true
        Prewarm.enabled = appPath   // [int] on in the app; tests that measure as the app runs turn it on
        if appPath { print("uiqa: app path (idle builds, rows off main, background engine start)") }
        UIQAMenuWatchdog.install()   // [int] a menu that tracks with no change for 2 s is cancelled (no test hangs in a menu)
        AudioWatch.start()   // [int] before anything can start audio
        UIQAEvents.installOuterLoopGuard()   // [int] (fuzzexit) no event post can stop swift-testing's main loop: every suite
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
