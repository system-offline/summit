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
    /// The window's undo manager (Edit › Undo, ⌘Z); stores register their undo actions here.
    let undoManager = UndoManager()
    let snapshot: Bool
    /// The main window (menus that pop up at the pointer).
    weak var window: NSWindow?
    /// Set when launched with --snapshot: timings for the report.
    var launchedAt = Date()
    var libraryLoadedAt: Date?

    /// Track info sheet: the track index being shown (nil = closed). `showTrackInfo(index)`.
    var trackInfoIndex: Int?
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
        library.undoManager = undoManager
        playlists.undoManager = undoManager
        pairs.undoManager = undoManager   // [library]
        if snapshot { player.publishesNowPlaying = false }
        library.onPayload.append { [weak playlists] p in playlists?.apply(p) }
        // [aklists] Library / Liked lists of a big library computed in the background right after it loads.
        library.onPayload.append { [weak library] _ in
            DispatchQueue.main.async { if let library { BrowseModel.shared.prewarm(library) } }
        }
        Prewarm.idle("track rows") { TrackCellPool.prewarmStep() }   // [aklib] track-list rows made at idle, not on a first visit's frame
        ShellPalette.shared.warm(self)   // [swshell] ⌘K opens within a frame
        TagPalette.shared.warm(self)   // and ⌘T
        Prewarm.idle("menu symbols") { MenuSymbols.warmStep() }   // [aklib] the track menu's symbols looked up + drawn once
        PLTreeCellPool.prewarm()   // [akplaylists] the Playlists list's rows, likewise
        PLTextWarm.start()   // [akplaylists] its CoreText shaping, off the main thread
    }

    /// Open the library database, load the library, start the background polling.
    func start() async {
        await startCore()
        if core.isOn { await loadLibrary() }
        if core.isOn { TagsUI.shared.install(self) }   // [tagui] tags: load, chips, menus
        if core.isOn { PairsUI.shared.install(self) }   // [library] pairs: load, scan set history, badges, ⌥-drop
        guard !snapshot else { await pollPending(); await pollDevices(); return }
        startPolling()
    }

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
        guard core.backend != nil else { return }
        core.onLibraryChanged = { [weak self] in Task { await self?.loadLibrary() } }
        core.onAnalysisChanged = { PerformModel.shared.analysisChanged(core: $0) }   // [swperf] new sections on loaded decks
        if core.importedThisLaunch {
            toasts.show(L("core.imported", en: "Summit now runs on its own library database. Your library was imported; details in Settings › Library database."))
        }
    }

    /// Background polling: sync devices (8 s), pending files / update progress (1.5 s while running, else 30 s),
    /// playlists edited on the phone (20 s, and when the window becomes key).
    func startPolling() {
        Task { [weak self] in
            while let self, !Task.isCancelled, self.syncAvailable {
                await self.pollDevices()
                try? await Task.sleep(for: .seconds(8))
            }
        }
        Task { [weak self] in
            while let self, !Task.isCancelled {
                await self.pollPending()
                try? await Task.sleep(for: .seconds(self.pending?.job.running == true ? 1.5 : 30))
            }
        }
        Task { [weak self] in
            while let self, !Task.isCancelled {
                try? await Task.sleep(for: .seconds(20))
                await self.pickUpPlaylistEdits()
            }
        }
    }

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

    func reload() async {
        if core.isOn { await loadLibrary() }
    }

    /// File › New Playlist: create one (from the selection when given) and open it.
    func newPlaylist(ids: [String] = [], name: String = "New Playlist", folder: Int? = nil) async {
        if let id = await playlists.create(name: name, ids: ids, folder: folder) {
            router.go(.playlists, String(id))
        }
    }
}
