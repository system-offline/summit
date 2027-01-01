import CryptoKit
import Foundation
import SummitUI

/// The show files (`shows/<track id>.json`) as the app replaces and restores them. The engine archives what it
/// replaces in `<track id>.versions/` (the newest 30); the app does the same before it removes or swaps a show.
enum LightShowFiles {
    private static func url(_ id: String) -> URL { LightModel.showsDir.appendingPathComponent("\(id).json") }
    private static func versionsDir(_ id: String) -> URL { LightModel.showsDir.appendingPathComponent("\(id).versions") }

    static func data(_ id: String) -> Data? { try? Data(contentsOf: url(id)) }
    static func digest(_ d: Data?) -> Data? { d.map { Data(SHA256.hash(data: $0)) } }

    /// Write a show file (nil = no show).
    static func write(_ id: String, _ d: Data?) {
        guard let d else { try? FileManager.default.removeItem(at: url(id)); return }
        try? FileManager.default.createDirectory(at: LightModel.showsDir, withIntermediateDirectories: true)
        try? d.write(to: url(id), options: .atomic)
    }

    private struct Edited: Decodable { struct Edit: Decodable {}; var edit: Edit? }
    /// Changed by hand in the timeline (the engine's `edit` stamp).
    static func isEdited(_ d: Data) -> Bool {
        guard d.range(of: Data("\"edit\"".utf8)) != nil else { return false }   // most shows: no decoding
        return (try? JSONDecoder().decode(Edited.self, from: d))?.edit != nil
    }
    static func isEdited(track id: String) -> Bool { data(id).map(isEdited) ?? false }

    /// Keep a copy of the current show with the earlier versions.
    static func archive(_ id: String) {
        guard let d = data(id) else { return }
        let dir = versionsDir(id)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        var t = Int(Date().timeIntervalSince1970 * 1000)
        while FileManager.default.fileExists(atPath: dir.appendingPathComponent("\(t).json").path) { t += 1 }
        try? d.write(to: dir.appendingPathComponent("\(t).json"), options: .atomic)
    }

    struct Version: Equatable {
        var url: URL
        /// When it was replaced.
        var date: Date
        var edited: Bool
        var state: LightShowState
        var title: String { date.formatted(date: .abbreviated, time: .shortened) }
        @MainActor var what: String {
            let s = LightNames.state(state)
            return edited ? L("light.ver.edited", en: "{s}, edited by hand", ["s": s]) : s
        }
    }

    /// Earlier versions of a track's show, newest first.
    static func versions(_ id: String) -> [Version] {
        let files = (try? FileManager.default.contentsOfDirectory(at: versionsDir(id), includingPropertiesForKeys: nil)) ?? []
        return files.compactMap { f -> (URL, Double)? in
            guard f.pathExtension == "json", let ms = Double(f.deletingPathExtension().lastPathComponent) else { return nil }
            return (f, ms)
        }
        .sorted { $0.1 > $1.1 }
        .compactMap { f, ms in
            guard let state = LightModel.readState(f) else { return nil }
            return Version(url: f, date: Date(timeIntervalSince1970: ms / 1000),
                           edited: (try? Data(contentsOf: f, options: .mappedIfSafe)).map(isEdited) ?? false, state: state)
        }
    }
}

/// One undo step that the message about it can take back by itself: ⌘Z undoes the latest action anywhere, the
/// message's Undo exactly the action it names. Whichever is used first uses the step up.
enum LightUndoStep {
    case command, message

    private final class Token { var used = false }

    /// Register a step; returns the message's Undo.
    @MainActor static func add(to um: UndoManager, name: String, _ revert: @escaping @MainActor (LightUndoStep) -> Void) -> @MainActor () -> Void {
        let token = Token()
        um.registerUndo(withTarget: token) { [token] _ in   // (the manager doesn't retain its target: the block does)
            MainActor.assumeIsolated {
                guard !token.used else { return }
                token.used = true
                revert(.command)
            }
        }
        um.setActionName(name)
        return { [weak um] in
            guard !token.used else { return }
            token.used = true
            um?.removeAllActions(withTarget: token)
            revert(.message)
        }
    }
}

/// One "generate" the user started. Stopping it drops the show being made and starts no other.
@MainActor final class LightGenRun {
    private(set) var stopped = false
    var task: Task<Void, Never>?
    func stop() { stopped = true; task?.cancel() }
}
