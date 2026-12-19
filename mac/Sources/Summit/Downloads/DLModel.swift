// [downloads] The Downloads page's model: accounts and followed lists (service layer), the delta (core), and the
// pipeline Sync → clean up → Send to Apple Music → imported → Summit playlists (+ Apple Music playlists) → analysis.
//
// One loop (`tick`) moves everything along while something is in flight: download jobs → the core's stages, the
// watched inbox for gated downloads, and "has Music imported it yet?" after a hand-off.
import AppKit
import Foundation
import Observation
import PerformEngine
import SummitKit
import SummitUI

/// Where this launch may put things. A launch on a scratch database (snapshots, UI tests, `SUMMIT_CORE_DB`) never
/// gets the real "Automatically Add to Music" folder, the real Music.app or the real ~/Downloads.
enum DLEnv {
    static let env = ProcessInfo.processInfo.environment

    static var homeMusic: String { FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Music").path }

    /// Inside the user's Music folder (after resolving symlinks)?
    static func isRealMusicPath(_ p: String) -> Bool {
        let r = URL(fileURLWithPath: p).resolvingSymlinksInPath().path
        let m = URL(fileURLWithPath: homeMusic).resolvingSymlinksInPath().path
        return r == m || r.hasPrefix(m + "/")
    }

    /// Music's Auto-Add folder for a library root (`…/Media.localized`).
    static func autoAddFolder(libraryRoot: String) -> String {
        URL(fileURLWithPath: libraryRoot).appendingPathComponent("Automatically Add to Music.localized").path
    }

    static let handoffKey = "downloads.handoffDir"
    static let musicPlaylistsKey = "downloads.musicPlaylists"
    static let watchDownloadsKey = "downloads.watchDownloads"

    /// "Add new tracks to Apple Music playlists": on unless turned off.
    static var musicPlaylists: Bool {
        get { UserDefaults.standard.object(forKey: musicPlaylistsKey) as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: musicPlaylistsKey) }
    }
    static var watchDownloads: Bool {
        get { UserDefaults.standard.object(forKey: watchDownloadsKey) as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: watchDownloadsKey) }
    }
}

@MainActor @Observable
final class DLModel {
    static let shared = DLModel()

    // wiring
    @ObservationIgnored private(set) var core: SummitCore?
    @ObservationIgnored private(set) var service: (any DLService)?
    @ObservationIgnored private(set) var music: (any DLMusicApp)?
    @ObservationIgnored private weak var app: AppModel?
    @ObservationIgnored private var dataDir: URL?
    @ObservationIgnored private var libraryRoot = ""
    /// A scratch launch: fake Music, scratch hand-off folder, no browser, no ~/Downloads.
    private(set) var scratch = false
    private(set) var attached = false
    private(set) var isMock = false
    /// The engine in this build has no service layer (and no mock was asked for).
    private(set) var unavailable = false

    // state
    private(set) var accounts: [DLAccount] = []
    private(set) var collections: [DLCollection] = []
    private(set) var delta: DLDelta?
    private(set) var jobs: [String: DLJob] = [:]
    private(set) var batch: DLBatch?
    private(set) var loaded = false
    private(set) var checking = false
    private(set) var checkStep: String?
    private(set) var sending = false
    private(set) var musicRunning = true
    /// Problems worth a line on the page (a list that didn't load, a playlist Music refused).
    private(set) var problems: [String] = []
    private(set) var lastCheckedAt: Date?
    /// The hand-off folder in use, and why it can't be used (nil = fine).
    private(set) var handoffDir = ""
    private(set) var handoffProblem: String?
    private(set) var stagingDir = ""
    private(set) var inboxDir = ""

    // view state
    var filterSource: Int64?
    var search = ""
    var selection: Set<Int64> = []
    var cursor: Int64?
    var collapsed: Set<String> = Set(UserDefaults.standard.stringArray(forKey: "downloads.collapsed") ?? ["have", "ignored"]) {
        didSet { if !scratch { UserDefaults.standard.set(Array(collapsed), forKey: "downloads.collapsed") } }
    }
    var findItem: DLItem?
    private(set) var findResult: DLFindResult?
    private(set) var findBusy = false
    private(set) var findError: String?
    private(set) var cartBusy: String?
    var connectService: String?
    var showOptions = false
    /// The cleanup list's working copies (saved to the core as they change).
    private(set) var edits: [Int64: DLEdit] = [:]
    private(set) var dismissedBatch: Int64 = Int64(UserDefaults.standard.integer(forKey: "downloads.dismissedBatch"))
    var rekordboxHelp = false

    @ObservationIgnored private var loop: Task<Void, Never>?
    @ObservationIgnored private var visible = false
    @ObservationIgnored private var lastJobState: [String: String] = [:]
    @ObservationIgnored private var firstJobsPass = true
    @ObservationIgnored private var editSaves: [Int64: Task<Void, Never>] = [:]
    @ObservationIgnored private var lastInboxScan = Date.distantPast
    @ObservationIgnored private var ticking = false
    @ObservationIgnored private var reconciling = false
    /// Scratch runs: the fake Music imports by itself (off in tests that step it by hand).
    @ObservationIgnored var fakeMusicAuto = true

    // MARK: - wiring

    /// Called when the screen first appears (and by tests with their own parts).
    func attach(_ app: AppModel) async {
        guard !attached, let core = app.core.core, let paths = app.core.paths else { return }
        self.app = app
        let scratch = app.snapshot || app.core.testMode || !(DLEnv.env["SUMMIT_CORE_DB"] ?? "").isEmpty
        let dataDir = paths.db.deletingLastPathComponent()
        var service: (any DLService)?
        var music: (any DLMusicApp)?
        let mockMode = DLEnv.env["SUMMIT_DL_MOCK"]
        let staging = (try? await core.dl("downloads.folders", as: DLFolders.self))
        if let mockMode, !mockMode.isEmpty, mockMode != "0" {
            let sample = await Self.librarySample(core)
            service = DLMockService(staging: URL(fileURLWithPath: staging?.staging ?? dataDir.appendingPathComponent("downloads/staging").path),
                                    inbox: URL(fileURLWithPath: staging?.inbox ?? dataDir.appendingPathComponent("downloads/inbox").path),
                                    signedIn: mockMode != "empty", librarySample: sample)
        } else if DLSourcesBridge.available(core), !scratch || DLEnv.env["SUMMIT_SOURCES_MOCK"] == "1" {
            service = DLSourcesBridge(core: core)
        } else if scratch {
            // A scratch launch never talks to the real services (or the Keychain): pretend ones instead.
            service = DLMockService(staging: URL(fileURLWithPath: staging?.staging ?? dataDir.appendingPathComponent("downloads/staging").path),
                                    inbox: URL(fileURLWithPath: staging?.inbox ?? dataDir.appendingPathComponent("downloads/inbox").path), librarySample: await Self.librarySample(core))
        }
        if scratch {
            let fake = DLFakeMusic(handoff: dataDir.appendingPathComponent("downloads/scratch-auto-add"), library: dataDir.appendingPathComponent("downloads/scratch-music-library"),
                                   running: DLEnv.env["SUMMIT_DL_MUSIC"] != "closed")
            _ = try? await core.dlRaw("folders.add", ["path": fake.library.path])
            music = fake
        } else {
            music = DLAppleMusic()
        }
        await attach(core: core, service: service, music: music, dataDir: dataDir, libraryRoot: paths.libraryRoot, scratch: scratch)
    }

    func attach(core: SummitCore, service: (any DLService)?, music: (any DLMusicApp)?, dataDir: URL, libraryRoot: String, scratch: Bool) async {
        self.core = core
        self.service = service
        self.music = music
        self.dataDir = dataDir
        self.libraryRoot = libraryRoot
        self.scratch = scratch
        isMock = service?.isMock ?? false
        unavailable = service == nil
        attached = true
        await syncFolders()
        resolveHandoff()
    }

    /// Tests: forget everything (a fresh model per test would fight the singleton the views use).
    func detach() {
        loop?.cancel(); loop = nil
        core = nil; service = nil; music = nil; app = nil
        attached = false; loaded = false
        accounts = []; collections = []; delta = nil; jobs = [:]; batch = nil; edits = [:]; problems = []
        lastJobState = [:]; firstJobsPass = true
        selection = []; cursor = nil; findItem = nil; filterSource = nil; search = ""
    }

    /// A few library tracks with a plain artist and title, the same ones every launch (the mock's "already have").
    private static func librarySample(_ core: SummitCore) async -> [(title: String, artist: String, ms: Int64)] {
        struct Row: Decodable, Sendable { var title: String?; var artist: String?; var durationMs: Int64? }
        guard let rows: [Row] = try? await core.dl("tracks.list", ["sort": "title", "limit": 1200]) else { return [] }
        let ok = rows.filter { r in
            guard let t = r.title, let a = r.artist, (r.durationMs ?? 0) > 0 else { return false }
            return t.count > 3 && t.count < 34 && a.count > 2 && a.count < 26 && a != "Unknown Artist" && !t.contains(" - ") && t.allSatisfy { $0.isASCII }
        }
        guard ok.count >= 7 else { return ok.map { ($0.title!, $0.artist!, $0.durationMs!) } }
        let step = ok.count / 7
        return (0..<7).map { i in let r = ok[i * step + step / 2]; return (r.title!, r.artist!, r.durationMs!) }
    }

    /// One staging folder for both halves: the service layer downloads into the folder the core guards.
    private func syncFolders() async {
        guard let core else { return }
        let mine = try? await core.dl("downloads.folders", as: DLFolders.self)
        stagingDir = mine?.staging ?? ""
        inboxDir = mine?.inbox ?? ""
        guard let service, let mine else { return }
        let also: [String]? = scratch ? [] : (DLEnv.watchDownloads ? [FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Downloads").path] : [])
        if let f = try? await service.setFolders(staging: mine.staging, inbox: mine.inbox, alsoWatch: also) {
            // The service layer keeps its own idea of the folders when it refuses ours: then the core follows it.
            if f.staging != mine.staging {
                _ = try? await core.dlRaw("settings.set", ["key": "downloads.staging_dir", "value": f.staging])
                stagingDir = f.staging
            }
            inboxDir = f.inbox
        }
    }

    /// The folder files are handed to Apple Music through. Real launches: the DJ's choice, else Music's own Auto-Add
    /// folder. Scratch launches: always the fake Music's scratch folder (`SUMMIT_DL_HANDOFF` may name another scratch
    /// folder); anything inside the real Music folder is refused there.
    func resolveHandoff() {
        handoffProblem = nil
        if scratch {
            let p = DLEnv.env["SUMMIT_DL_HANDOFF"].flatMap { $0.isEmpty ? nil : $0 } ?? (music as? DLFakeMusic)?.handoff.path ?? ""
            if p.isEmpty || DLEnv.isRealMusicPath(p) {
                handoffDir = ""
                handoffProblem = DLS.handoffScratchRefused
                return
            }
            try? FileManager.default.createDirectory(atPath: p, withIntermediateDirectories: true)
            handoffDir = p
            return
        }
        let custom = UserDefaults.standard.string(forKey: DLEnv.handoffKey).flatMap { $0.isEmpty ? nil : $0 }
        handoffDir = custom ?? DLEnv.autoAddFolder(libraryRoot: libraryRoot)
        var isDir: ObjCBool = false
        if !FileManager.default.fileExists(atPath: handoffDir, isDirectory: &isDir) || !isDir.boolValue {
            handoffProblem = DLS.handoffMissing(handoffDir)
        }
    }

    func setHandoff(_ path: String?) {
        guard !scratch else { return }
        UserDefaults.standard.set(path, forKey: DLEnv.handoffKey)
        resolveHandoff()
    }

    // MARK: - loading

    func appear(_ app: AppModel) {
        visible = true
        Task {
            await attach(app)
            await reload()
            startLoop()
            // A first look after a while: check the lists without being asked (never in snapshots: they script it).
            if !app.snapshot, !checking, anyFollowed, lastCheckedAt.map({ Date().timeIntervalSince($0) > 900 }) ?? true { await check() }
        }
    }

    func disappear() { visible = false }

    var anyConnected: Bool { accounts.contains { $0.connected && $0.signIn != "none" } }
    var anyFollowed: Bool { collections.contains { $0.selected } }

    func reload() async {
        guard let core else { loaded = true; return }
        if let service {
            if let a = try? await service.accounts(verify: false) { accounts = a }
            if let c = try? await service.collections(fetch: false) { collections = c }
        }
        await loadDelta()
        batch = try? await core.dl("downloads.batch", as: DLBatch.self)
        musicRunning = music?.isRunning ?? true
        loaded = true
    }

    func loadDelta() async {
        guard let core else { return }
        do {
            let d: DLDelta = try await core.dl("downloads.delta")
            delta = d
            lastCheckedAt = d.sources.compactMap(\.lastCheckedAt).max().map { Date(timeIntervalSince1970: Double($0) / 1000) }
            let live = Set(d.items.map(\.id))
            selection = selection.intersection(live)
            for it in d.items where it.groupKind == .staged && edits[it.id] == nil { edits[it.id] = Self.startingEdit(it) }
            edits = edits.filter { live.contains($0.key) }
        } catch {
            note("\(error)")
        }
    }

    private func note(_ s: String) {
        if !problems.contains(s) { problems.append(s); if problems.count > 4 { problems.removeFirst() } }
    }
    func clearProblems() { problems = [] }

    // MARK: - derived

    func items(_ g: DLGroup) -> [DLItem] {
        guard let d = delta else { return [] }
        let q = search.trimmingCharacters(in: .whitespaces).lowercased()
        return d.items.filter { it in
            it.groupKind == g && (filterSource == nil || it.sources.contains(filterSource!) || (it.sources.isEmpty && g != .have))
                && (q.isEmpty || it.title.lowercased().contains(q) || it.artist.lowercased().contains(q))
        }
    }
    func count(_ g: DLGroup) -> Int { items(g).count }
    var visibleGroups: [DLGroup] { DLGroup.allCases.filter { count($0) > 0 } }
    /// Row order as shown (collapsed groups left out): what ↑ / ↓ walk through.
    var visibleItems: [DLItem] { visibleGroups.filter { !collapsed.contains($0.rawValue) }.flatMap(items) }
    func source(for c: DLCollection) -> DLSource? { delta?.sources.first { $0.extId == c.id } }
    func item(_ id: Int64) -> DLItem? { delta?.items.first { $0.id == id } }
    func job(_ it: DLItem) -> DLJob? { it.job.flatMap { jobs[$0] } }
    var readyItems: [DLItem] { delta?.items.filter { $0.groupKind == .ready } ?? [] }
    var stagedItems: [DLItem] { delta?.items.filter { $0.groupKind == .staged } ?? [] }
    var downloading: [DLItem] { delta?.items.filter { $0.groupKind == .syncing && $0.stage != "failed" } ?? [] }
    var busy: Bool { checking || !downloading.isEmpty }
    /// The latest hand-off's result line is shown until dismissed.
    var showBatch: DLBatch? {
        guard let b = batch, let id = b.batch, id != dismissedBatch, b.total > 0 else { return nil }
        return b
    }
    func dismissBatch() {
        guard let id = batch?.batch else { return }
        dismissedBatch = id
        if scratch { return }
        UserDefaults.standard.set(Int(id), forKey: "downloads.dismissedBatch")
    }

    // MARK: - accounts and lists

    func connect(_ service: String) { connectService = service }

    func signOut(_ s: String) {
        Task {
            try? await service?.signOut(service: s)
            await reload()
        }
    }

    /// After a sign-in finished: read which lists there are.
    func connected() async {
        connectService = nil
        guard let service else { return }
        if let a = try? await service.accounts(verify: true) { accounts = a }
        if let c = try? await service.collections(fetch: true) { collections = c }
    }

    /// Tick / untick a list. Ticking checks it right away, so its numbers appear without another click.
    func follow(_ c: DLCollection, _ on: Bool) {
        Task {
            guard let service, let core else { return }
            do {
                try await service.select(collection: c.id, selected: on)
                if let i = collections.firstIndex(where: { $0.id == c.id }) { collections[i].selected = on }
                _ = try await core.dlRaw("downloads.source.put", sourceParams(c, enabled: on))
                if on { await check(only: [c.id]) } else { await loadDelta() }
            } catch { app?.toasts.error(Self.plain(error)) }
        }
    }

    private func sourceParams(_ c: DLCollection, enabled: Bool) -> [String: Any] {
        var p: [String: Any] = ["service": c.service, "kind": c.kind, "ext_id": c.id, "name": c.title, "enabled": enabled]
        if let u = c.url { p["url"] = u }
        if let n = c.trackCount { p["remote_count"] = n }
        return p
    }

    func setPlaylistName(_ s: DLSource, _ name: String) {
        Task {
            guard let core else { return }
            _ = try? await core.dlRaw("downloads.source.put", ["service": s.service, "kind": s.kind, "ext_id": s.extId, "name": s.name, "playlist_name": name])
            await loadDelta()
        }
    }

    static func plain(_ e: Error) -> String { (e as? DLError)?.plain ?? "\(e)" }

    // MARK: - check and sync

    /// Read the followed lists from the services and work out the delta.
    func check(only: [String]? = nil) async {
        guard let service, let core, !checking else { return }
        checking = true
        checkStep = DLS.stepLists
        defer { checking = false; checkStep = nil }
        do {
            if only == nil {
                if let a = try? await service.accounts(verify: true) { accounts = a }
                collections = try await service.collections(fetch: true)
            }
            let followed = collections.filter { $0.selected && (only == nil || only!.contains($0.id)) }
            // The core's list of followed lists mirrors the service layer's ticks.
            var ids: [String: Int64] = [:]
            struct ID: Decodable, Sendable { var id: Int64 }
            for c in collections where only == nil || only!.contains(c.id) {
                if c.selected || source(for: c) != nil {
                    let r: ID = try await core.dl("downloads.source.put", sourceParams(c, enabled: c.selected))
                    ids[c.id] = r.id
                }
            }
            guard !followed.isEmpty else { await loadDelta(); return }
            let errors = (try? await service.refresh(collections: followed.map(\.id))) ?? [:]
            for (k, c) in followed.enumerated() {
                guard let sid = ids[c.id] else { continue }
                checkStep = DLS.stepReading(c.title, k + 1, followed.count)
                if let e = errors[c.id] {
                    _ = try? await core.dlRaw("downloads.ingest", ["source": sid, "error": e])
                    note("\(c.title): \(e)")
                    continue
                }
                do {
                    let raw = try await service.tracks(collection: c.id)
                    _ = try await core.dlRaw("downloads.ingest", "{\"source\": \(sid), \"tracks\": \(String(decoding: raw, as: UTF8.self))}")
                } catch {
                    let m = Self.plain(error)
                    _ = try? await core.dlRaw("downloads.ingest", ["source": sid, "error": m])
                    note("\(c.title): \(m)")
                }
            }
            checkStep = DLS.stepMatching
            await loadDelta()
        } catch {
            note(Self.plain(error))
        }
    }

    /// The one button: check every followed list, then download everything that is ready.
    func sync() {
        Task {
            await check()
            download(readyItems)
        }
    }

    func download(_ items: [DLItem]) {
        let jobIDs = Array(Set(items.filter { $0.groupKind == .ready || $0.stage == "failed" }.compactMap(\.job)))
        guard !jobIDs.isEmpty, let service, let core else { return }
        Task {
            do {
                for j in jobIDs { _ = try? await core.dlRaw("downloads.stage", ["job": j, "stage": "queued"]) }
                for j in jobIDs { lastJobState[j] = "queued" }
                try await service.retryOrDownload(jobIDs, known: jobs)
                await loadDelta()
                startLoop()
            } catch { app?.toasts.error(Self.plain(error)) }
        }
    }

    func cancelDownloads() {
        let ids = Array(Set(downloading.compactMap(\.job)))
        Task {
            try? await service?.cancel(ids: ids)
            await tick()
        }
    }

    /// A gated free download: open its page; the saved file is picked up from the inbox.
    func open(_ it: DLItem) {
        guard let job = it.job, let service else { return }
        Task {
            try? await service.download(ids: [job])
            try? await service.opened(id: job)
            if let j = try? await service.jobs() { jobs = Dictionary(uniqueKeysWithValues: j.map { ($0.id, $0) }) }
            if let u = (jobs[job]?.needsYou?.url ?? it.link?.url ?? it.url).flatMap(URL.init(string:)) { openInBrowser(u) }
            startLoop()
        }
    }

    func openInBrowser(_ url: URL) {
        // Scratch runs and the pretend services never open a browser.
        guard !scratch, !isMock else { return }
        NSWorkspace.shared.open(url)
    }

    func openPage(_ it: DLItem) {
        if let u = it.url.flatMap(URL.init(string:)) { openInBrowser(u) }
    }

    /// Files dropped on the page (a free download saved somewhere else): copied into the inbox, where the service
    /// layer matches them to the tracks waiting for a file. The originals stay where they are.
    func dropped(_ urls: [URL]) {
        let audio = urls.filter { ["m4a", "mp3", "wav", "aiff", "aif", "flac", "zip"].contains($0.pathExtension.lowercased()) }
        guard !audio.isEmpty, !inboxDir.isEmpty else { return }
        Task {
            let inbox = URL(fileURLWithPath: inboxDir)
            try? FileManager.default.createDirectory(at: inbox, withIntermediateDirectories: true)
            var copied = 0
            for u in audio {
                let dst = inbox.appendingPathComponent(u.lastPathComponent)
                if !FileManager.default.fileExists(atPath: dst.path), (try? FileManager.default.copyItem(at: u, to: dst)) != nil { copied += 1 }
            }
            let claimed = (try? await service?.scanInbox()) ?? 0
            await tick()
            app?.toasts.show(DLS.droppedToast(copied, claimed))
        }
    }

    // MARK: - decisions (all undoable)

    func ignore(_ ids: [Int64], _ on: Bool = true) {
        guard !ids.isEmpty else { return }
        Task {
            await decide(ids, on ? "ignore" : "unignore")
            app?.toasts.show(on ? DLS.ignoredToast(ids.count) : DLS.restoredToast(ids.count), undo: { [weak self] in self?.ignore(ids, !on) })
        }
    }

    /// "That's a different version": the match is rejected for good (until undone).
    func different(_ it: DLItem) {
        guard let m = it.match else { return }
        Task {
            await decide([it.id], "different", track: m.trackUid)
            app?.toasts.show(DLS.differentToast, undo: { [weak self] in Task { await self?.decide([it.id], "forget", track: m.trackUid) } })
        }
    }

    /// "That's the same track" on a hint.
    func same(_ it: DLItem, _ m: DLMatch) {
        Task {
            await decide([it.id], "same", track: m.trackUid)
            app?.toasts.show(DLS.sameToast, undo: { [weak self] in Task { await self?.decide([it.id], "forget", track: m.trackUid) } })
        }
    }

    func decide(_ ids: [Int64], _ action: String, track: String? = nil) async {
        guard let core else { return }
        for id in ids {
            var p: [String: Any] = ["item": id, "action": action]
            if let track { p["track"] = track }
            _ = try? await core.dlRaw("downloads.decide", p)
        }
        await loadDelta()
    }

    // MARK: - find and cart

    func find(_ it: DLItem) {
        findItem = it
        findResult = nil
        findError = nil
        findBusy = true
        Task {
            defer { findBusy = false }
            guard let service else { return }
            do { findResult = try await service.find(trackID: it.job ?? it.extId) } catch { findError = Self.plain(error) }
        }
    }

    func closeFind() { findItem = nil; findResult = nil; findError = nil }

    func addToCart(_ m: DLStoreMatch) {
        guard let it = findItem, let service, let core else { return }
        cartBusy = m.id
        Task {
            defer { cartBusy = nil }
            do {
                let out = try await service.saveForPurchase(m)
                let c = DLCarted(service: m.service, title: m.mixName.map { "\(m.title) (\($0))" } ?? m.title, artist: m.artist, url: out.openUrl ?? m.url, result: out.result)
                _ = try await core.dlRaw("downloads.carted", ["item": it.id, "carted": DLJSON.object(c)])
                await loadDelta()
                findItem = item(it.id)
                if out.result == "needs_you", let u = URL(string: out.url ?? m.url) { openInBrowser(u) }
                app?.toasts.show(DLS.cartToast(out.result, DLS.serviceName(m.service)), undo: { [weak self] in
                    Task { _ = try? await core.dlRaw("downloads.carted", ["item": it.id, "carted": NSNull()]); await self?.loadDelta() }
                })
            } catch { findError = Self.plain(error) }
        }
    }

    // MARK: - cleanup

    /// What the cleanup starts from: the service's names, the mix name split out of the title.
    static func startingEdit(_ it: DLItem) -> DLEdit {
        if var e = it.edit, e.title != nil || e.artist != nil || e.playlists != nil {
            if e.playlists == nil { e.playlists = it.playlists }
            return e
        }
        var title = it.title, mix: String?
        if title.hasSuffix(")"), let open = title.lastIndex(of: "("), open > title.startIndex {
            mix = String(title[title.index(after: open)..<title.index(before: title.endIndex)])
            title = String(title[..<open]).trimmingCharacters(in: .whitespaces)
        }
        return DLEdit(title: title, artist: it.artist, mix: mix, album: it.album, playlists: it.playlists, artPath: it.edit?.artPath, addedTo: nil)
    }

    func edit(_ id: Int64) -> DLEdit { edits[id] ?? item(id).map(Self.startingEdit) ?? DLEdit() }

    func setEdit(_ id: Int64, _ change: (inout DLEdit) -> Void) {
        var e = edit(id)
        change(&e)
        edits[id] = e
        editSaves[id]?.cancel()
        editSaves[id] = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(350))
            guard !Task.isCancelled else { return }
            await self?.saveEdit(id)
        }
    }

    private func saveEdit(_ id: Int64) async {
        guard let core, let e = edits[id] else { return }
        _ = try? await core.dlRaw("downloads.edit", ["item": id, "edit": DLJSON.object(e)])
    }

    /// Put the staged items in `ids` into a playlist too (or take them out): the bulk action.
    func togglePlaylist(_ name: String, for ids: [Int64]) {
        let all = ids.allSatisfy { edit($0).playlists?.contains(name) ?? false }
        for id in ids {
            setEdit(id) { e in
                var p = e.playlists ?? []
                if all { p.removeAll { $0 == name } } else if !p.contains(name) { p.append(name) }
                e.playlists = p
            }
        }
    }

    /// Back to the names the service gave.
    func resetEdit(_ ids: [Int64]) {
        for id in ids { if var it = item(id) { it.edit = nil; let e = Self.startingEdit(it); setEdit(id) { $0 = e } } }
    }

    /// A dropped image becomes the cover: copied into the staging folder first (the core only reads art from there).
    func setArt(_ id: Int64, from url: URL) {
        guard !stagingDir.isEmpty else { return }
        let dir = URL(fileURLWithPath: stagingDir).appendingPathComponent("art")
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let dst = dir.appendingPathComponent("\(id)-\(Int(Date().timeIntervalSince1970)).\(url.pathExtension.isEmpty ? "jpg" : url.pathExtension)")
        guard (try? FileManager.default.copyItem(at: url, to: dst)) != nil else { return }
        setEdit(id) { $0.artPath = dst.path }
    }

    /// Throw staged downloads away (before hand-off). Undo downloads them again.
    func discard(_ ids: [Int64]) {
        guard let core, !ids.isEmpty else { return }
        let items = ids.compactMap(item)
        Task {
            _ = try? await core.dlRaw("downloads.discard", ["items": ids])
            await loadDelta()
            // A job none of whose files are staged any more is forgotten, so it can be downloaded again.
            let stillStaged = Set(stagedItems.compactMap(\.job))
            let gone = Array(Set(items.compactMap(\.job)).subtracting(stillStaged))
            if !gone.isEmpty {
                try? await service?.remove(ids: gone, deleteFiles: false)
                for g in gone { lastJobState[g] = nil; jobs[g] = nil }
            }
            app?.toasts.show(DLS.discardedToast(ids.count), undo: { [weak self] in
                guard let self else { return }
                self.download(ids.compactMap(self.item))
            })
        }
    }

    // MARK: - hand-off

    func send(_ ids: [Int64]? = nil) {
        guard let core, !sending else { return }
        let ids = ids ?? stagedItems.map(\.id)
        guard !ids.isEmpty else { return }
        resolveHandoff()
        guard handoffProblem == nil, !handoffDir.isEmpty else { app?.toasts.error(handoffProblem ?? DLS.handoffScratchRefused); return }
        sending = true
        Task {
            defer { sending = false }
            for t in editSaves.values { t.cancel() }
            for id in ids { await saveEdit(id) }
            do {
                let r: DLHandoff = try await core.dl("downloads.handoff", ["items": ids, "folder": handoffDir])
                for f in r.failed { note(f.error) }
                selection = []
                await reload()
                startLoop()
            } catch { app?.toasts.error(Self.plain(error)) }
        }
    }

    func openMusic() {
        music?.open()
        musicRunning = music?.isRunning ?? true
    }

    // MARK: - the loop

    private var active: Bool {
        guard let d = delta else { return false }
        if d.items.contains(where: { $0.groupKind == .syncing && $0.stage != "failed" || $0.groupKind == .handed }) { return true }
        if jobs.values.contains(where: { $0.state == "needs_you" && $0.needsYou?.openedAtMs != nil || $0.state == "queued" || $0.state == "running" }) { return true }
        if let b = batch, b.imported > b.analysed, b.batch != dismissedBatch { return true }
        return false
    }

    func startLoop() {
        guard loop == nil else { return }
        loop = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                await self.tick()
                if !self.active && !self.visible { break }
                try? await Task.sleep(for: .milliseconds(self.active ? 700 : 4000))
            }
            self?.loop = nil
        }
    }

    /// One pass: jobs → stages, the inbox, the hand-off. Public for tests (they step it instead of waiting).
    func tick() async {
        guard let core, attached, !ticking else { return }
        ticking = true
        defer { ticking = false }
        var changed = false
        if let service, let list = try? await service.jobs() {
            jobs = Dictionary(list.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
            for j in list {
                let before = lastJobState[j.id]
                guard before != j.state else { continue }
                lastJobState[j.id] = j.state
                // First pass after a launch: only finish what was in flight when the app quit.
                let inFlight = delta?.items.contains { $0.job == j.id && ($0.stage == "queued" || $0.stage == "downloading") } ?? false
                if firstJobsPass && !inFlight { continue }
                switch j.state {
                case "queued": _ = try? await core.dlRaw("downloads.stage", ["job": j.id, "stage": "queued"]); changed = true
                case "running": _ = try? await core.dlRaw("downloads.stage", ["job": j.id, "stage": "downloading"]); changed = true
                case "done":
                    _ = try? await core.dlRaw("downloads.stage", ["job": j.id, "stage": "staged", "files": DLJSON.object(j.files)])
                    changed = true
                case "failed":
                    _ = try? await core.dlRaw("downloads.stage", ["job": j.id, "stage": "failed", "error": j.error ?? DLS.downloadFailed])
                    changed = true
                case "cancelled":
                    if inFlight { _ = try? await core.dlRaw("downloads.stage", ["job": j.id, "stage": NSNull()]); changed = true }
                default: break
                }
            }
            firstJobsPass = false
            // Gated downloads the DJ opened: look in the inbox for what they saved.
            if list.contains(where: { $0.state == "needs_you" && $0.needsYou?.openedAtMs != nil }), Date().timeIntervalSince(lastInboxScan) > 2 {
                lastInboxScan = Date()
                if ((try? await service.scanInbox()) ?? 0) > 0 { changed = true }
            }
        }
        let handed = delta?.items.contains { $0.groupKind == .handed } ?? false
        if handed {
            musicRunning = music?.isRunning ?? true
            if fakeMusicAuto { await fakeImport(3) }
            if let r = await reconcile(scan: true), !r.imported.isEmpty { changed = true }
        } else if let b = batch, b.imported > b.analysed || b.waiting > 0 {
            batch = try? await core.dl("downloads.batch", as: DLBatch.self)
        }
        if changed || handed || delta?.items.contains(where: { $0.groupKind == .syncing }) == true { await loadDelta() }
    }

    /// Scratch runs: the stand-in Music "imports" up to `limit` waiting files into its scratch library folder.
    func fakeImport(_ limit: Int) async {
        guard let core, let fake = music as? DLFakeMusic, fake.importPending(limit: limit) > 0 else { return }
        _ = await reconcile(scan: true)
        for _ in 0..<100 {
            try? await Task.sleep(for: .milliseconds(60))
            if let r = await reconcile(scan: false), !r.scanning { break }
        }
    }

    /// Ask the core which handed-off files have arrived in the library, and finish those (playlists, queue).
    @discardableResult
    private func reconcile(scan: Bool) async -> DLReconcile? {
        // One at a time: two overlapping calls would both report the same arrivals (and add them to playlists twice).
        guard let core, !reconciling else { return nil }
        reconciling = true
        defer { reconciling = false }
        guard let r: DLReconcile = try? await core.dl("downloads.reconcile", ["scan": scan]) else { return nil }
        batch = r.status
        if !r.imported.isEmpty { await imported(r.imported) }
        return r
    }

    /// Tracks that just became library tracks: tell the download queue, Apple Music's playlists, and the app's library.
    private func imported(_ list: [DLImported]) async {
        let jobIDs = Array(Set(list.compactMap { i in item(i.item)?.job }))
        if !jobIDs.isEmpty { try? await service?.markImported(ids: jobIDs) }
        if DLEnv.musicPlaylists, let music {
            let adds = list.filter { !$0.playlists.isEmpty }.map { DLPlaylistAdd(path: $0.path, title: $0.title, artist: $0.artist, playlists: $0.playlists) }
            if !adds.isEmpty {
                let r = await music.addToPlaylists(adds)
                for e in r.errors { note(DLS.musicPlaylistProblem(e)) }
            }
        }
        if let app {
            await app.loadLibrary()
            await app.playlists.refreshIfChanged()
        }
    }

    // MARK: - keyboard

    /// Move the cursor by `d` rows; with `extend`, grow the selection.
    func move(_ d: Int, extend: Bool = false) {
        let rows = visibleItems
        guard !rows.isEmpty else { return }
        let i = cursor.flatMap { c in rows.firstIndex { $0.id == c } }
        let n = min(max((i ?? (d > 0 ? -1 : rows.count)) + d, 0), rows.count - 1)
        cursor = rows[n].id
        if extend { selection.insert(rows[n].id) } else { selection = [rows[n].id] }
    }

    func click(_ id: Int64, command: Bool, shift: Bool) {
        if shift, let c = cursor {
            let rows = visibleItems.map(\.id)
            if let a = rows.firstIndex(of: c), let b = rows.firstIndex(of: id) { selection.formUnion(rows[min(a, b)...max(a, b)]) }
        } else if command {
            if selection.contains(id) { selection.remove(id) } else { selection.insert(id) }
        } else {
            selection = [id]
        }
        cursor = id
    }

    var selectedItems: [DLItem] { delta?.items.filter { selection.contains($0.id) } ?? [] }

    /// Return / Space: the obvious thing for what is selected.
    func primaryAction() {
        let sel = selectedItems
        guard let first = sel.first else { return }
        switch first.groupKind {
        case .ready: download(sel.filter { $0.groupKind == .ready })
        case .needsYou: open(first)
        case .unavailable: find(first)
        case .toBuy: openPage(first)
        case .ignored: ignore(sel.filter { $0.groupKind == .ignored }.map(\.id), false)
        case .syncing: download(sel.filter { $0.stage == "failed" })
        case .staged: send(sel.filter { $0.groupKind == .staged }.map(\.id))
        case .have, .handed: break
        }
    }

    func selectAll() { selection = Set(visibleItems.map(\.id)) }

    func toggle(_ g: DLGroup) {
        if collapsed.contains(g.rawValue) { collapsed.remove(g.rawValue) } else { collapsed.insert(g.rawValue) }
    }
}

extension DLService {
    /// Start downloads; jobs that failed or were cancelled before are retried.
    func retryOrDownload(_ ids: [String], known: [String: DLJob]) async throws {
        let again = ids.filter { ["failed", "cancelled"].contains(known[$0]?.state ?? "") }
        let fresh = ids.filter { !again.contains($0) }
        if !fresh.isEmpty { try await download(ids: fresh) }
        if !again.isEmpty { try await retry(ids: again) }
    }
}
