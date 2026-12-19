// [downloads] Apple Music, as far as the Downloads page deals with it, behind one interface:
//
//   - is Music running (files wait in "Automatically Add to Music" until it is),
//   - open it (only ever on the DJ's click),
//   - put the NEW tracks Summit just handed over into Apple Music playlists (approved by the user 2026-12-19:
//     append only; nothing existing is removed, reordered or edited; on by default, Settings › Downloads turns it off).
//
// `DLAppleMusic` is the real thing (AppleScript through NSAppleScript; macOS asks once for permission to control
// Music). `DLFakeMusic` stands in for it in tests, snapshots and every scratch run: it records what it was asked and
// "imports" by moving files from the scratch hand-off folder into a scratch library folder. Which one a launch gets
// is decided in one place, `DLEnv.music`: a launch on a scratch database NEVER gets the real one.
import AppKit
import Foundation

struct DLPlaylistAdd: Sendable, Hashable {
    /// Where Music put the file (the library's copy, as Summit's scan found it).
    var path: String
    var title: String
    var artist: String
    var playlists: [String]
}

struct DLPlaylistResult: Sendable {
    var added = 0
    /// Plain words per failure ("Music isn't allowed to be controlled: …").
    var errors: [String] = []
}

protocol DLMusicApp: AnyObject, Sendable {
    var isFake: Bool { get }
    var isRunning: Bool { get }
    func open()
    /// Append each file's track to each named playlist (made if missing). Never removes or reorders anything.
    func addToPlaylists(_ adds: [DLPlaylistAdd]) async -> DLPlaylistResult
}

final class DLAppleMusic: DLMusicApp, @unchecked Sendable {
    let isFake = false
    static let bundleID = "com.apple.Music"

    var isRunning: Bool { !NSRunningApplication.runningApplications(withBundleIdentifier: Self.bundleID).isEmpty }

    func open() {
        guard let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: Self.bundleID) else { return }
        let cfg = NSWorkspace.OpenConfiguration()
        cfg.activates = false
        NSWorkspace.shared.openApplication(at: url, configuration: cfg)
    }

    /// The script for one batch. `add <file> to <playlist>` on a file that is already in the library adds that same
    /// library track to the playlist (it does not import a second copy), which is exactly "append this track".
    /// Arguments travel as a list (`on run argv`), never spliced into the script text, so a title can't change it.
    static let script = """
    on run argv
        set added to 0
        set problems to {}
        tell application id "com.apple.Music"
            repeat with pair in argv
                set thePath to item 1 of pair
                set theList to item 2 of pair
                try
                    if not (exists user playlist theList) then
                        make new user playlist with properties {name:theList}
                    end if
                    set theFile to (POSIX file thePath) as alias
                    set dupes to (every file track of user playlist theList whose location is theFile)
                    if (count of dupes) is 0 then
                        add theFile to user playlist theList
                        set added to added + 1
                    end if
                on error errText
                    set end of problems to (theList & ": " & errText)
                end try
            end repeat
        end tell
        return {added, problems}
    end run
    """

    func addToPlaylists(_ adds: [DLPlaylistAdd]) async -> DLPlaylistResult {
        let pairs = adds.flatMap { a in a.playlists.map { (a.path, $0) } }
        guard !pairs.isEmpty else { return DLPlaylistResult() }
        return await Task.detached(priority: .utility) { Self.execute(source: Self.script, pairs: pairs) }.value
    }

    /// Runs a script shaped like `script` (returns `{added, problems}`) with the pairs as its argv: an Apple event
    /// to the compiled script's `run` handler. Separate from `script` so a test can check the plumbing with a
    /// script that talks to no application.
    static func execute(source: String, pairs: [(String, String)]) -> DLPlaylistResult {
        var out = DLPlaylistResult()
        guard let s = NSAppleScript(source: source) else { out.errors.append("couldn't build the Music script"); return out }
        var err: NSDictionary?
        guard s.compileAndReturnError(&err) else { out.errors.append("Music script: \(err?[NSAppleScript.errorMessage] ?? "didn't compile")"); return out }
        let argv = NSAppleEventDescriptor.list()
        for (i, p) in pairs.enumerated() {
            let pair = NSAppleEventDescriptor.list()
            pair.insert(NSAppleEventDescriptor(string: p.0), at: 1)
            pair.insert(NSAppleEventDescriptor(string: p.1), at: 2)
            argv.insert(pair, at: i + 1)
        }
        // 'aevt' / 'oapp': the event a script's `run` handler answers.
        let event = NSAppleEventDescriptor(eventClass: AEEventClass(0x61657674), eventID: AEEventID(0x6F617070), targetDescriptor: nil,
                                           returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
        // The direct object is argv itself (as `osascript` passes it).
        event.setParam(argv, forKeyword: keyDirectObject)
        let r = s.executeAppleEvent(event, error: &err)
        if let err {
            let n = err[NSAppleScript.errorNumber] as? Int
            let m = err[NSAppleScript.errorMessage] as? String ?? "Music didn't answer"
            // -1743: the user said no to "Summit wants to control Music"
            out.errors.append(n == -1743 ? "Summit isn't allowed to control Music. Allow it in System Settings › Privacy & Security › Automation, then use “Add to Apple Music playlists” again." : m)
            return out
        }
        if r.numberOfItems >= 1 { out.added = Int(r.atIndex(1)?.int32Value ?? 0) }
        if r.numberOfItems >= 2, let probs = r.atIndex(2) {
            for i in stride(from: 1, through: probs.numberOfItems, by: 1) { if let t = probs.atIndex(i)?.stringValue { out.errors.append(t) } }
        }
        return out
    }
}

/// Tests, snapshots, scratch runs: no Apple events, no Music.app. Records the playlist adds; "imports" by moving
/// what is in the scratch hand-off folder into `library` (a scratch folder the scratch database watches).
final class DLFakeMusic: DLMusicApp, @unchecked Sendable {
    let isFake = true
    private let lock = NSLock()
    private var _running = true
    private var _adds: [DLPlaylistAdd] = []
    /// The scratch "Automatically Add to Music" folder and the scratch library folder it imports into.
    let handoff: URL
    let library: URL

    init(handoff: URL, library: URL, running: Bool = true) {
        self.handoff = handoff
        self.library = library
        _running = running
        precondition(!DLEnv.isRealMusicPath(handoff.path) && !DLEnv.isRealMusicPath(library.path), "the fake Music must never be pointed at the real Music folder")
        try? FileManager.default.createDirectory(at: handoff, withIntermediateDirectories: true)
        try? FileManager.default.createDirectory(at: library, withIntermediateDirectories: true)
    }

    var isRunning: Bool { lock.withLock { _running } }
    var adds: [DLPlaylistAdd] { lock.withLock { _adds } }
    func open() { lock.withLock { _running = true } }
    func setRunning(_ on: Bool) { lock.withLock { _running = on } }

    func addToPlaylists(_ adds: [DLPlaylistAdd]) async -> DLPlaylistResult {
        lock.withLock { _adds.append(contentsOf: adds) }
        return DLPlaylistResult(added: adds.reduce(0) { $0 + $1.playlists.count })
    }

    /// What Music does with its Auto-Add folder: move up to `limit` audio files into the library. Returns how many.
    @discardableResult
    func importPending(limit: Int = .max) -> Int {
        guard isRunning else { return 0 }
        let fm = FileManager.default
        let files = ((try? fm.contentsOfDirectory(at: handoff, includingPropertiesForKeys: nil)) ?? [])
            .filter { ["wav", "m4a", "mp3", "aiff", "aif", "flac"].contains($0.pathExtension.lowercased()) }
            .sorted { $0.lastPathComponent < $1.lastPathComponent }
        var n = 0
        for f in files.prefix(limit) {
            let stem = f.deletingPathExtension().lastPathComponent
            let artist = stem.components(separatedBy: " - ").first ?? "Unknown Artist"
            let dir = library.appendingPathComponent(artist).appendingPathComponent("Unknown Album")
            try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
            let dst = dir.appendingPathComponent(f.lastPathComponent)
            if (try? fm.moveItem(at: f, to: dst)) != nil { n += 1 }
        }
        return n
    }
}
