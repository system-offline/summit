import AppKit
import Foundation
import Observation
import SummitCoreKit
import SummitKit
import SummitUI

/// Everything the window shares. Screens read stores from the environment:
/// `@Environment(LibraryStore.self)`, `PlaylistStore`, `PlayerStore`, `ToastCenter`, `Router`, `AppModel`.
@MainActor @Observable
final class AppModel {
    let api: APIClient
    let toasts = ToastCenter()
    let library: LibraryStore
    let playlists: PlaylistStore
    /// [library] "Mixes well with" pairs.
    let pairs: PairStore
    /// [tagui] Tags, sound axes, filters (TagsUI.swift).
    let tags: TagStore
    let player: PlayerStore
    let art: ArtCache
    let router: Router
    /// Summit's own library database (perform/core) and services: the app's only data source.
    let core: CoreModel
    /// Undo for the library, playlists, tags, pairs and hot cues; stores register their undo actions here.
    let undoManager = SummitUndoManager()
    /// Undo for the lights (rig, shows, films), on its own: ⌘Z anywhere else never reaches the live rig.
    let lightUndo = SummitUndoManager()
    let snapshot: Bool
    /// The main window (menus that pop up at the pointer).
    weak var window: NSWindow?
    /// Set when launched with --snapshot: timings for the report.
    var launchedAt = Date()
    var libraryLoadedAt: Date?

    /// Track info sheet: the track index being shown (nil = closed). `showTrackInfo(index)`. Kept as the song's id: a
    /// library reload moves the rows, and the sheet stays on its song (or closes when it is gone).
    var trackInfoIndex: Int? {
        get { trackInfoID.flatMap { library.index(of: $0) } }
        set { trackInfoID = newValue.flatMap { library.track(at: $0)?.id } }
    }
    private var trackInfoID: String?
    /// Search options (the top bar ⚙): result count 1…2000 and match mode; persisted.
    var searchCount: Int = UserDefaults.standard.object(forKey: "search.n") as? Int ?? 60 {
        didSet { searchCount = min(max(searchCount, 1), 2000); UserDefaults.standard.set(searchCount, forKey: "search.n") }
    }
    var searchMode: SearchMode = SearchMode(rawValue: UserDefaults.standard.string(forKey: "search.mode") ?? "") ?? .both {
        didSet { UserDefaults.standard.set(searchMode.rawValue, forKey: "search.mode") }
    }
    /// Devices for the sidebar Sync LED (polled every 8 s). `syncAvailable` is false when device sync says 403:
    /// the Devices section is hidden.
    var syncDevices: [SyncDeviceStatus] = []
    var syncAvailable = true
    /// Library update state for the Tools button (new-files indicator).
    var pending: PendingInfo?
    /// True after a library update this window watched finished: offer "Reload".
    var updateFinished = false

    /// The screen in the window being used.
    private var activeScreen: Screen { (ShellWindows.shared?.activeRouter ?? router).screen }

    /// What ⌘Z works on in a window showing `screen`: the newest step made there, else that screen's own kind.
    func undoManager(for screen: Screen) -> UndoManager {
        let here = [undoManager, lightUndo].filter { $0.latest?.origin == screen.rawValue }
        return here.max { ($0.latest?.stamp ?? 0) < ($1.latest?.stamp ?? 0) } ?? (screen == .lighting ? lightUndo : undoManager)
    }

    /// ⌘Z says what it did, and on Perform it never takes back something made on another screen without a click.
    private func attach(_ m: SummitUndoManager) {
        m.origin = { [weak self] in MainActor.assumeIsolated { self?.activeScreen.rawValue } }
        m.allow = { [weak self, weak m] name, origin, redo in
            MainActor.assumeIsolated {
                guard let self, self.activeScreen == .perform, origin != Screen.perform.rawValue else { return true }
                self.toasts.show(UndoS.elsewhere(name, origin.flatMap(Screen.init(rawValue:))?.title), action: redo ? UndoS.redo : UndoS.undo) { m?.undoNow(redo: redo) }
                return false
            }
        }
        m.did = { [weak self] name, redo in
            MainActor.assumeIsolated {
                guard let self, !name.isEmpty, !((ShellWindows.shared?.keyWindow ?? self.window)?.firstResponder is NSText) else { return }
                self.toasts.show(redo ? UndoS.redone(name) : UndoS.undone(name), seconds: 3)
            }
        }
    }

    init(api: APIClient = APIClient(), route: Route? = nil, snapshot: Bool = false) {
        KeyLoop.install()   // [aklower] (tests build an AppModel without the AppDelegate)
        self.api = api
        self.snapshot = snapshot
        library = LibraryStore(api: api, toasts: toasts)
        playlists = PlaylistStore(api: api, toasts: toasts)
        pairs = PairStore(api: api, toasts: toasts)   // [library]
        tags = TagStore(api: api)   // [tagui]
        player = PlayerStore(api: api, library: library, toasts: toasts)
        art = ArtCache(api: api)
        router = Router(initial: route, persist: !snapshot)
        core = CoreModel(paths: CorePaths.resolve(testMode: snapshot), testMode: snapshot)
        if !snapshot {
            RowStage.isLiveHeld = { LiveActivityGate.shared.isActive }
            RowStage.onLinkState = { active, id in RuntimeWatchdog.shared.noteDisplayLinkActive("rowstage", active: active, id: id) }
            RowStage.onLinkTick = { id in RuntimeWatchdog.shared.noteDisplayLinkFrame("rowstage", id: id) }
            Prewarm.isLiveHeld = { LiveActivityGate.shared.isActive }
            LiveMode.shared.attach(core: core, toasts: toasts)
            core.shouldDeferBackup = { LiveActivityGate.shared.isActive }
            core.onBackupDeferred = { RuntimeWatchdog.shared.logEvent("backup deferred (live or deck playing)") }
            _ = LiveActivityGate.shared.addObserver { [weak library] active in
                if !active {
                    Prewarm.kick()
                    PLTextWarm.start()
                    if let library { BrowseModel.shared.prewarm(library) }
                }
            }
            MemoryPressureController.shared.attach(app: self)
            LightModel.shared.attach(self)
        }
        library.undoManager = undoManager
        playlists.undoManager = undoManager
        pairs.undoManager = undoManager   // [library]
        player.heldBack = { [weak self] in
            let p = PerformModel.shared
            guard p.audioOn, p.engine != nil else { return false }
            self?.toasts.show(PerfS.playerPaused)
            return true
        }
        lightUndo.levelsOfUndo = 15
        for m in [undoManager, lightUndo] { attach(m) }
        if !snapshot {
            MemoryPressureController.shared.registerTrimHandler { [weak self] in
                BrowseModel.shared.trimMemory()
                self?.lightUndo.removeAllActions()
                self?.undoManager.removeAllActions()
            }
        }
        if snapshot { player.publishesNowPlaying = false }
        library.onPayload.append { [weak playlists] p in playlists?.apply(p) }
        // [aklists] Library / Liked lists of a big library computed in the background right after it loads.
        let isSnap = snapshot
        library.onPayload.append { [weak library] _ in
            DispatchQueue.main.async {
                if let library, !LiveActivityGate.shared.isActive { BrowseModel.shared.prewarm(library) }
                if !isSnap { LightModel.shared.refreshShows() }
            }
        }
        Prewarm.idle("track rows") { TrackCellPool.prewarmStep() }   // [aklib] track-list rows made at idle, not on a first visit's frame
        ShellPalette.shared.warm(self)   // [swshell] ⌘K opens within a frame
        TagPalette.shared.warm(self)   // and ⌘T
        Prewarm.idle("menu symbols") { MenuSymbols.warmStep() }   // [aklib] the track menu's symbols looked up + drawn once
        PLTreeCellPool.prewarm()   // [akplaylists] the Playlists list's rows, likewise
        if !LiveActivityGate.shared.isActive { PLTextWarm.start() }   // [akplaylists] its CoreText shaping, off the main thread
    }

    /// Open the library database, load the library, start the background polling.
    func start() async {
        if !snapshot {
            AudioOutputModel.shared.player = player
            AudioOutputModel.shared.apply()
            AudioOutputModel.shared.startListening()
        }
        core.onRecovered = { [weak self] in await self?.coreStarted() }
        await startCore()
        await coreStarted()
        guard !snapshot else { await pollPending(); await pollDevices(); return }
        startPolling()
    }

    /// The database is open (at launch, or after a copy was put back): load the library.
    private func coreStarted() async {
        if core.isOn {
            hookCore()
            LiveMode.shared.syncPausedForCoreIfLive()
        }
        if core.isOn { await loadLibrary() }
        if core.isOn { TagsUI.shared.install(self) }   // [tagui] tags: load, chips, menus
        if core.isOn { PairsUI.shared.install(self) }   // [library] pairs: load, scan set history, badges, ⌥-drop
    }

    enum Reopen { case asItIs, backup(CoreBackup), oldLibrary }

    /// The database is missing or didn't open: try again as it is, with a daily copy in its place, or from the old library.
    func reopenCore(_ how: Reopen = .asItIs) async {
        guard coreFailed, !reopening else { return }
        reopening = true
        defer { reopening = false }
        switch how {
        case .asItIs: await core.retryOpen()
        case .backup(let b): await core.restore(b)
        case .oldLibrary: await core.importOldLibrary()
        }
        if case .failed(let m) = core.phase { return toasts.error(L("core.stillFailed", en: "The library still doesn't open: {m}", ["m": m])) }
        guard case .backup = how, core.isOn else { return }
        guard let aside = core.replacedFolder else { return toasts.show(L("core.restored2", en: "Your library is back, as it was in that backup.")) }
        toasts.show(L("core.restored", en: "Your library is back, as it was in that backup. The file that didn't open is kept."),
                    action: L("core.reveal", en: "Show in Finder"), seconds: 12) { NSWorkspace.shared.activateFileViewerSelecting([aside]) }
    }
    private(set) var reopening = false
    var coreFailed: Bool { if case .failed = core.phase { return true }; return false }

    func showTrackInfo(_ index: Int) { trackInfoIndex = index }

    /// While the core opens / imports / loads: what the loading screen says (nil = no core).
    var coreLoadingText: String? {
        switch core.phase {
        case .off: return nil
        case .importing: return L("core.importing", en: "Importing your library into Summit's own database (first launch, a few seconds)…")
        case .opening: return L("core.opening", en: "Opening your library…")
        case .ready: return library.state.isLoaded ? nil : L("loading") + "…"
        case .failed: return nil
        }
    }

    /// Open Summit's own database (first run: import a copy of the old one) and install it as the stores' data
    /// source.
    func startCore() async {
        await core.start(api: api)
        if case .failed(let m) = core.phase {
            toasts.error(L("core.failed2", en: "Summit's library database didn't open ({m}). See Settings › Library database.", ["m": m]))
        }
        if let e = core.restoreError {
            toasts.error(L("core.restoreFailed2", en: "The library copy couldn't be put back ({m}). Your library is as it was.", ["m": e]))
        }
    }

    private func hookCore() {
        core.onLibraryChanged = { [weak self] in Task { await self?.loadLibrary() } }
        core.onAnalysisChanged = { [weak self] in
            PerformModel.shared.analysisChanged(core: $0)   // [swperf] new sections on loaded decks
            self?.showNewAnalysis()
        }
        if core.importedThisLaunch {
            toasts.show(L("core.imported", en: "Summit now runs on its own library database. Your library was imported; details in Settings › Library database."))
        }
    }

    /// Background polling: sync devices (8 s), pending files / update progress (1.5 s while running, else 30 s),
    /// playlists edited on the phone (20 s, and when the window becomes key).
    func startPolling() {
        guard !polling else { return }   // (again after a recovery)
        polling = true
        Task { [weak self] in
            while let self, !Task.isCancelled, self.syncAvailable {
                if !LiveActivityGate.shared.isActive {
                    await self.pollDevices()
                }
                try? await Task.sleep(for: .seconds(8))   // ADR-0014
            }
        }
        Task { [weak self] in
            while let self, !Task.isCancelled {
                if !LiveActivityGate.shared.isActive {
                    await self.pollPending()
                }
                try? await Task.sleep(for: .seconds(self.pending?.job.running == true ? 1.5 : 30))   // ADR-0014
            }
        }
        Task { [weak self] in
            while let self, !Task.isCancelled {
                try? await Task.sleep(for: .seconds(20))   // ADR-0014
                if !LiveActivityGate.shared.isActive {
                    await self.pickUpPlaylistEdits()
                }
            }
        }
    }

    @ObservationIgnored private var polling = false

    func pollDevices() async {
        do { let d = try await api.syncDeviceList(); if d != syncDevices { syncDevices = d } }   // [uifix] change-only
        catch let e as SummitError { if case .http(403, _) = e { syncAvailable = false; syncDevices = [] } }
        catch {}
    }

    func pollPending() async {
        let wasRunning = pending?.job.running == true
        guard let p = try? await api.pending() else { return }
        if p != pending { pending = p }   // [uifix] change-only: an idle window doesn't re-render every poll
        if wasRunning && !p.job.running { updateFinished = true }
    }

    /// Playlists changed on the phone (written to the core by built-in phone sync): replace ours when they differ
    /// (only when no local edit is in flight).
    func pickUpPlaylistEdits() async {
        guard playlists.state.isLoaded else { return }
        await playlists.refreshIfChanged()
    }

    func startUpdate() async {
        do { pending?.job = try await api.startUpdate(); updateFinished = false; await pollPending() }
        catch { toasts.error(error, prefix: "Couldn't start the update") }
    }

    func stopUpdate() async {
        do { pending?.job = try await api.stopUpdate() } catch { toasts.error(error) }
    }

    func loadLibrary() async {
        await library.load()
        if library.state.isLoaded, libraryLoadedAt == nil { libraryLoadedAt = Date() }
    }

    /// Songs got their BPM and key: the lists show them, at most every 20 s while a long analysis runs.
    private func showNewAnalysis() {
        let counts = core.status?.analysis.counts ?? [:]
        let done = ["beatgrid", "key"].map { counts[$0]?["done"] ?? 0 }
        guard done != analysisShown else { return }
        analysisShown = done
        guard analysisReload == nil else { return }
        analysisReload = Task { [weak self] in
            let wait = self?.analysisShownAt.map { max(0, 20 - Date().timeIntervalSince($0)) } ?? 0
            try? await Task.sleep(for: .seconds(wait))
            guard let self, !Task.isCancelled else { return }
            self.analysisReload = nil
            self.analysisShownAt = Date()
            await self.loadLibrary()
        }
    }
    @ObservationIgnored private var analysisReload: Task<Void, Never>?
    @ObservationIgnored private var analysisShownAt: Date?
    @ObservationIgnored private var analysisShown: [Int] = []

    func reload() async {
        if core.isOn { await loadLibrary() }
    }

    /// File › New Playlist: create one (from the selection when given) and open it.
    func newPlaylist(ids: [String] = [], name: String = "New Playlist", folder: Int? = nil) async {
        // (On Perform the decks stay on screen: the playlist is in its sidebar, and the message names it.)
        if let id = await playlists.create(name: name, ids: ids, folder: folder), activeScreen != .perform {
            router.go(.playlists, String(id))
        }
    }
}

@MainActor enum UndoS {
    static var undo: String { L("undo.undo", en: "Undo") }
    static var redo: String { L("undo.redo", en: "Redo") }
    static func undone(_ n: String) -> String { L("undo.undone", en: "Undone: {n}", ["n": n]) }
    static func redone(_ n: String) -> String { L("undo.redone", en: "Redone: {n}", ["n": n]) }
    static func elsewhere(_ n: String, _ screen: String?) -> String {
        let what = n.isEmpty ? L("undo.change", en: "a change") : "“\(n)”"
        return screen.map { L("undo.elsewhere", en: "Nothing undone: the last step was {n}, in {s}", ["n": what, "s": $0]) }
            ?? L("undo.elsewhere2", en: "Nothing undone: the last step was {n}, not made in Perform", ["n": what])
    }
}
