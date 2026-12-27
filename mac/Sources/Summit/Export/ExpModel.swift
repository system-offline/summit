// Export (perform/export through `sc_call "export.*"`): rekordbox XML and CDJ/XDJ USB sticks from Summit's own
// library. The model talks to the in-process core; calls block, so they run off the main thread.
import AppKit
import Foundation
import Observation
import PerformEngine
import SummitKit
import SummitUI

// MARK: - Wire types (snake_case → camelCase by SummitCore's decoder)

struct ExpPlaylist: Decodable, Identifiable, Hashable {
    var id: Int64
    var parentId: Int64?
    var kind: String
    var name: String
    var export: Bool
    var count: Int
    var isFolder: Bool { kind == "folder" }
}

struct ExpVolume: Decodable, Identifiable, Hashable {
    var name: String
    var path: String
    var summitStick: Bool
    var foreignRekordbox: Bool
    var uuid: String?
    /// The music library is on it: only ever read, never a target.
    var holdsLibrary: Bool?
    var usable: Bool { holdsLibrary != true }
    var id: String { path }
}

struct ExpChange: Decodable, Identifiable, Hashable {
    var uid: String
    var title: String
    var what: String
    var reasons: [String]
    var id: String { uid + what }
}

struct ExpCheck: Decodable, Hashable {
    var name: String
    var ok: Bool
    var detail: String
}

struct ExpVerify: Decodable, Hashable {
    var ok: Bool
    var checks: [ExpCheck]
    var tracks: [String: [String]]
}

struct ExpReport: Decodable, Hashable {
    var target: String?
    var dryRun: Bool?
    var tracks: Int?
    var added: Int?
    var updated: Int?
    var removed: Int?
    var unchanged: Int?
    var skipped: Int?
    /// Missing on the Mac, left on the stick.
    var kept: Int?
    var freeBytes: Int64?
    var needBytes: Int64?
    /// "yes" | "after_removing" | "no"
    var room: String?
    /// Playlists with a song in them more than once (players list it once).
    var playlistsDoubled: [String]?
    var copiedBytes: Int64?
    var playlists: Int?
    var playlistsAdded: [String]?
    var playlistsRemoved: [String]?
    var playlistsChanged: [String]?
    var changes: [ExpChange]?
    var written: [String]?
    var ms: Int?
    var verify: ExpVerify?
    /// No longer wanted, but not as Summit left them (or never its own): still on the stick.
    var leftAlone: [String]?
    /// Where the databases of a library that was replaced are kept.
    var replacedKept: String?
}

struct ExpPlan: Decodable {
    var report: ExpReport
    var foreign: Bool?
    var summitStick: Bool?
    var exists: Bool?
}

struct ExpProgressState: Decodable, Hashable {
    var phase: String
    var done: Int
    var total: Int
    var bytesDone: Int64
    var bytesTotal: Int64
    var current: String?
    var finished: Bool
    var error: String?
    var report: ExpReport?
}

struct ExpProgressReply: Decodable {
    var running: Bool
    var progress: ExpProgressState?
}

struct ExpIssue: Decodable, Hashable {
    var code: String
    var blocking: Bool
}

struct ExpGrid: Decodable, Hashable {
    var source: String
    var importedFrom: String?
    var bpm: Double
    var firstBeatMs: Double
    var dynamic: Bool
}

struct ExpTiming: Decodable, Hashable {
    var offsetMs: Double
    var basis: String
    var extraFrames: Int?
    var adjustMs: Double?
}

struct ExpWhyTrack: Decodable, Identifiable, Hashable {
    var id: Int64
    var uid: String
    var title: String
    var artist: String?
    var path: String?
    var fileOk: Bool
    var format: String?
    var bpm: Double?
    var key: String?
    var grid: ExpGrid?
    var cues: Int
    var analysis: [String: String]?
    var timing: ExpTiming?
    var issues: [ExpIssue]
}

struct ExpWhy: Decodable {
    var tracks: [ExpWhyTrack]
}

struct ExpTargetRow: Decodable, Identifiable {
    struct Settings: Decodable { var playlists: [Int64]? }
    var id: Int64
    var kind: String
    var name: String
    var location: String?
    var volumeUuid: String?
    var settings: Settings?
    var lastExportAt: Int64?
}

struct ExpEnvelope<T: Decodable>: Decodable {
    var ok: T?
    var error: String?
}

// MARK: - Model

@MainActor @Observable
final class ExpModel {
    enum Kind: String, Hashable { case usb, xml }

    let core: SummitCore?

    var kind: Kind = .usb
    var playlists: [ExpPlaylist] = []
    var selected: Set<Int64> = []
    var volumes: [ExpVolume] = []
    /// The USB target: a mounted volume's path, or a folder the user dropped / picked.
    var usbPath: String? { didSet { if usbPath != oldValue { replaceForeign = false; foreignFound = false } } }
    var xmlPath: String? { didSet { replaceXML = false; lookForXML() } }
    /// There is a file at `xmlPath`; it is only replaced when the user said so: in the save panel, or with "Replace it".
    private(set) var xmlExists = false
    var replaceXML = false
    func lookForXML() { xmlExists = xmlPath.map { (try? FileManager.default.attributesOfItem(atPath: $0)) != nil } ?? false }
    /// "Replace it", for the stick chosen now: another stick, or this one pulled out, asks again.
    var replaceForeign = false
    /// The export itself found a library that isn't Summit's (nothing was previewed before).
    private(set) var foreignFound = false
    var foreign: Bool { foreignFound || (plan?.foreign ?? selectedVolume?.foreignRekordbox ?? false) }
    func failed(_ e: String) {
        if e.hasPrefix("foreign_export") { foreignFound = true }
        error = ExpText.error(e)
    }
    var deviceLibrary = true
    var oneLibrary = true

    var plan: ExpPlan?
    var planning = false
    var progress: ExpProgressState?
    var running = false
    var error: String?
    var why: [String: ExpWhyTrack] = [:]
    var targets: [ExpTargetRow] = []

    @ObservationIgnored private var poll: Task<Void, Never>?

    init(core: SummitCore?) { self.core = core }

    var targetPath: String? { kind == .usb ? usbPath : xmlPath }
    var selectedVolume: ExpVolume? { volumes.first { $0.path == usbPath } }
    var needsReplaceConfirm: Bool { kind == .xml ? xmlExists && !replaceXML : foreign && !replaceForeign }
    var canRun: Bool { core != nil && targetPath != nil && !selected.isEmpty && !running && !needsReplaceConfirm && plan?.report.room != "no" }

    // MARK: calls

    private nonisolated static func call<T: Decodable & Sendable>(_ core: SummitCore, _ method: String, _ params: [String: Any] = [:], as: T.Type) async throws -> T {
        let json = String(decoding: try JSONSerialization.data(withJSONObject: params), as: UTF8.self)
        return try await Task.detached(priority: .userInitiated) {
            let data = try core.callRaw(method, json)
            let d = JSONDecoder()
            d.keyDecodingStrategy = .convertFromSnakeCase
            let e = try d.decode(ExpEnvelope<T>.self, from: data)
            if let err = e.error { throw ExpError.message(err) }
            guard let ok = e.ok else { throw ExpError.message("\(method): empty reply") }
            return ok
        }.value
    }

    enum ExpError: Error, CustomStringConvertible {
        case message(String)
        var description: String { if case .message(let m) = self { return m }; return "" }
    }

    private func params() -> [String: Any] {
        var o: [String: Any] = ["verify": true, "device_library": deviceLibrary, "one_library": oneLibrary, "replace_foreign": replaceForeign, "replace_xml": replaceXML]
        let ref = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Documents/rekordbox.xml").path
        if FileManager.default.fileExists(atPath: ref) { o["reference_xml"] = ref }  // a user export: measures each MP3's timing class
        return [
            "target": ["kind": kind == .usb ? "device_usb" : "rekordbox_xml", "location": targetPath ?? ""],
            "playlists": Array(selected),
            "options": o,
        ]
    }

    func load() async {
        guard let core else { return }
        do {
            playlists = try await Self.call(core, "export.playlists", as: [ExpPlaylist].self)
            targets = (try? await Self.call(core, "export.targets", as: [ExpTargetRow].self)) ?? []
            await refreshVolumes()
            // Pick up the last run: its target and playlists.
            if selected.isEmpty, let last = targets.first {
                kind = last.kind == "rekordbox_xml" ? .xml : .usb
                if kind == .xml { xmlPath = last.location } else if volumes.contains(where: { $0.path == last.location && $0.usable }) { usbPath = last.location }
                let there = Set(playlists.map(\.id))   // one that was deleted since is no pick
                selected = whole((last.settings?.playlists ?? []).filter(there.contains))
            }
            let p = try await Self.call(core, "export.progress", as: ExpProgressReply.self)
            if p.running { running = true; progress = p.progress; startPolling() }
        } catch { self.error = "\(error)" }
    }

    func refreshVolumes() async {
        guard let core else { return }
        volumes = (try? await Self.call(core, "export.volumes", as: [ExpVolume].self)) ?? []
        volumesChanged()
        if usbPath == nil, volumes.filter(\.usable).count == 1 { usbPath = volumes.first(where: \.usable)?.path }
    }

    func volumesChanged() {
        if let p = usbPath, !volumes.contains(where: { $0.path == p }) { replaceForeign = false }
        if selectedVolume?.usable == false { usbPath = nil }
    }

    func preview() {
        guard let core, targetPath != nil, !selected.isEmpty else { return }
        planning = true; error = nil
        let p = params()
        Task {
            defer { planning = false }
            do {
                plan = try await Self.call(core, "export.plan", p, as: ExpPlan.self)
                await loadWhy()
            } catch { self.error = "\(error)"; plan = nil }
        }
    }

    func loadWhy() async {
        guard let core else { return }
        if let w = try? await Self.call(core, "export.why", ["playlists": Array(selected)], as: ExpWhy.self) {
            why = Dictionary(w.tracks.map { ($0.uid, $0) }, uniquingKeysWith: { a, _ in a })
        }
    }

    func start() {
        guard let core, canRun else { return }
        error = nil; running = true; progress = nil
        let p = params()
        Task {
            do {
                struct Started: Decodable { var runId: Int64 }
                _ = try await Self.call(core, "export.start", p, as: Started.self)
                startPolling()
            } catch { failed("\(error)"); running = false; lookForXML() }
        }
    }

    func cancel() {
        guard let core else { return }
        Task { _ = try? await Self.call(core, "export.cancel", as: Bool.self) }
    }

    private func startPolling() {
        poll?.cancel()
        guard let core else { return }
        poll = Task { [weak self] in
            while !Task.isCancelled {
                guard let r = try? await Self.call(core, "export.progress", as: ExpProgressReply.self) else { break }
                guard let self else { return }
                self.progress = r.progress
                if !r.running {
                    self.running = false
                    if let e = r.progress?.error { self.failed(e) } else { self.foreignFound = false }
                    self.lookForXML()
                    if r.progress?.error == nil, self.kind == .xml, self.xmlExists { self.replaceXML = true }   // Summit's own now
                    await self.loadWhy()
                    await self.refreshVolumes()
                    break
                }
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
    }

    func stop() { poll?.cancel() }

    /// The export screen on show, if any: it says itself how the export ended.
    @ObservationIgnored static weak var shown: ExpModel?

    /// The sheet closed during an export: say when it is done, or what went wrong. (Keeps the model until then.)
    func watchWithoutSheet(_ toasts: ToastCenter?) {
        guard let core, let toasts else { return }
        let target = targetPath, onVolume = kind == .usb && selectedVolume != nil
        Task {
            while true {
                try? await Task.sleep(for: .milliseconds(500))
                guard let r = try? await Self.call(core, "export.progress", as: ExpProgressReply.self) else { return }
                if r.running { continue }
                running = false
                if Self.shown == nil { Self.sayEnd(r.progress, target: target, onVolume: onVolume, toasts) }
                return
            }
        }
    }

    static func sayEnd(_ p: ExpProgressState?, target: String?, onVolume: Bool, _ toasts: ToastCenter) {
        let name = target.map { ($0 as NSString).lastPathComponent } ?? ""
        if let e = p?.error { toasts.error(L("exp.bg.failed", en: "The export to {n} didn't finish: {e}", ["n": name, "e": ExpText.error(e)])) }
        else if p?.report?.verify?.ok == false { toasts.error(L("exp.bg.bad", en: "The export to {n} is done, but reading it back found problems. Export again to repair it.", ["n": name])) }
        else if onVolume { toasts.show(L("exp.bg.doneVolume", en: "The export is done and everything is on {n}. Eject it before you pull it out.", ["n": name]), seconds: 12) }
        else { toasts.show(L("exp.bg.done", en: "The export to {n} is done.", ["n": name]), seconds: 12) }
    }

    /// Snapshot fixture: target, playlists, then preview (or export, into a scratch target only).
    func applyShot(_ s: String) {
        let parts = s.split(separator: ":", omittingEmptySubsequences: false).map(String.init)
        guard parts.count >= 3 else { return }
        kind = parts[0] == "xml" ? .xml : .usb
        if kind == .xml { xmlPath = parts[1] } else { usbPath = parts[1] }
        selected = Set(parts[2].split(separator: ",").compactMap { Int64($0) })
        if parts.count > 3, parts[3] == "export" { start() } else { preview() }
    }

    // MARK: selection

    func children(of id: Int64?) -> [ExpPlaylist] { playlists.filter { $0.parentId == id } }

    func depth(_ p: ExpPlaylist) -> Int {
        var d = 0, cur = p.parentId
        let byId = Dictionary(playlists.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        while let c = cur, let n = byId[c] { d += 1; cur = n.parentId }
        return d
    }

    private func subtree(_ id: Int64) -> [Int64] {
        [id] + children(of: id).flatMap { subtree($0.id) }
    }

    func toggle(_ p: ExpPlaylist) {
        let ids = subtree(p.id)
        if selected.contains(p.id) {
            selected.subtract(ids)
            // A ticked folder exports everything in it: with one of its playlists off, it is no longer ticked itself.
            let byId = Dictionary(playlists.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
            var up = p.parentId
            while let f = up { selected.remove(f); up = byId[f]?.parentId }
        } else { selected.formUnion(ids) }
        plan = nil
    }

    /// Picks with everything inside a picked folder ticked too: what the export takes.
    func whole(_ ids: [Int64]) -> Set<Int64> { Set(ids.flatMap(subtree)) }

    func selectFlagged() { selected = whole(playlists.filter(\.export).map(\.id)); plan = nil }

    // MARK: targets

    func chooseFolder() {
        let p = NSOpenPanel()
        p.canChooseDirectories = true; p.canChooseFiles = false; p.canCreateDirectories = true
        p.message = L("exp.pickFolder", en: "Pick the USB stick (or an empty folder to try it out)")
        if p.runModal() == .OK, let u = p.url { usbPath = u.path; plan = nil }
    }

    func chooseXML() {
        let p = NSSavePanel()
        p.nameFieldStringValue = "Summit.xml"
        p.allowedContentTypes = [.xml]
        p.message = L("exp.pickXML", en: "Where to save the rekordbox XML (then import it in rekordbox › Preferences › Advanced)")
        if p.runModal() == .OK, let u = p.url { chosen(xml: u.path) }
    }

    /// From the save panel, which has asked already when there is a file with that name.
    func chosen(xml path: String) { xmlPath = path; replaceXML = xmlExists; plan = nil }

    /// Drag & drop: a folder → USB target, an .xml file → XML target (nobody asked: a file that is there isn't replaced
    /// without "Replace it").
    func dropped(_ url: URL) {
        var isDir: ObjCBool = false
        FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir)
        if isDir.boolValue { kind = .usb; usbPath = url.path } else if url.pathExtension.lowercased() == "xml" { kind = .xml; xmlPath = url.path }
        plan = nil
    }
}

// MARK: - Text

@MainActor
enum ExpText {
    static func issue(_ code: String) -> String {
        switch code {
        case "no_file": return L("exp.i.noFile", en: "No audio file")
        case "file_missing": return L("exp.i.fileMissing", en: "File missing: not exported")
        case "no_grid": return L("exp.i.noGrid", en: "No beat grid: players will analyze BPM themselves")
        case "grid_unanalyzed": return L("exp.i.gridUnanalyzed", en: "Imported BPM without a first beat: analyze it for an in-phase grid")
        case "no_key": return L("exp.i.noKey", en: "No key")
        case "no_waveform": return L("exp.i.noWaveform", en: "No waveform yet: the player shows a blank waveform")
        case "mp3_offset_assumed": return L("exp.i.mp3Assumed", en: "MP3 timing assumed (+1 frame): no rekordbox reference grid to measure it")
        case "mp3_unreadable": return L("exp.i.mp3Unreadable", en: "MP3 header unreadable: no timing correction")
        default: return code
        }
    }

    static func what(_ w: String) -> String {
        switch w {
        case "added": return L("exp.w.added", en: "New")
        case "updated": return L("exp.w.updated", en: "Updated")
        case "audio": return L("exp.w.audio", en: "File changed")
        case "removed": return L("exp.w.removed", en: "Removed")
        case "skipped": return L("exp.w.skipped", en: "Skipped")
        case "kept": return L("exp.w.kept", en: "Kept")
        default: return L("exp.w.unchanged", en: "Unchanged")
        }
    }

    /// The core's errors that name a question of this screen, in its words.
    static func error(_ e: String) -> String {
        if e.hasPrefix("xml_exists") { return L("exp.e.xmlThere", en: "There is already a file with this name. Tick “Replace it”, or save under another name.") }
        if e.hasPrefix("foreign_export") { return L("exp.e.foreign", en: "This stick has a rekordbox library Summit didn't write, or one that was changed since. Tick “Replace it” to go on.") }
        return e
    }

    static func phase(_ p: String) -> String {
        switch p {
        case "flushing": return L("exp.p.flushing", en: "Making sure everything is on the drive")
        case "reading": return L("exp.p.reading", en: "Reading the library")
        case "removing": return L("exp.p.removing", en: "Removing what left")
        case "tracks": return L("exp.p.tracks", en: "Copying tracks and writing analysis")
        case "database": return L("exp.p.database", en: "Writing the player databases")
        case "verifying": return L("exp.p.verifying", en: "Reading it back to check")
        case "writing": return L("exp.p.writing", en: "Writing the XML")
        case "done": return L("exp.p.done", en: "Done")
        case "failed": return L("exp.p.failed", en: "Failed")
        default: return L("exp.p.starting", en: "Starting")
        }
    }

    static func basis(_ b: String) -> String {
        switch b {
        case "mp3_measured": return L("exp.b.measured", en: "measured against your rekordbox grid")
        case "mp3_default": return L("exp.b.default", en: "assumed (most files)")
        case "mp3_no_tag": return L("exp.b.noTag", en: "no encoder delay tag")
        case "mp3_unreadable": return L("exp.b.unreadable", en: "header unreadable")
        default: return L("exp.b.none", en: "not needed")
        }
    }

    static func bytes(_ n: Int64) -> String { ByteCountFormatter.string(fromByteCount: n, countStyle: .file) }
}
