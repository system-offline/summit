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
    let player: PlayerStore
    let art: ArtCache
    let server: ServerMonitor
    let router: Router
    /// Summit's own library database (perform/core): the app's source of truth when on. The Python service is then
    /// the optional "Summit helper" (vibe search, Discover, map layout of new tracks, phone/device sync).
    let core: CoreModel
    /// Keeps the phone (which syncs through the helper) in step with the core. nil when the core is off.
    var bridge: HelperBridge?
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
    /// Devices for the sidebar Sync LED (polled every 8 s). `syncAvailable` is false when the server says 403
    /// (not on the Mac that runs Summit): the Devices section is hidden.
    var syncDevices: [SyncDeviceStatus] = []
    var syncAvailable = true
    /// Library update state for the Tools button (new-files indicator).
    var pending: PendingInfo?
    /// True after a library update this window watched finished: offer "Reload".
    var updateFinished = false
    /// The server is on this Mac (local-only features like Sync and LAN admin work).
    var isLocalServer: Bool { ["127.0.0.1", "localhost", "::1"].contains(api.base.host ?? "") }

    init(api: APIClient = APIClient(), route: Route? = nil, snapshot: Bool = false) {
        self.api = api
        self.snapshot = snapshot
        library = LibraryStore(api: api, toasts: toasts)
        playlists = PlaylistStore(api: api, toasts: toasts)
        player = PlayerStore(api: api, library: library, toasts: toasts)
        art = ArtCache(api: api)
        server = ServerMonitor(api: api)
        router = Router(initial: route, persist: !snapshot)
        core = CoreModel(paths: CorePaths.resolve(testMode: snapshot && ProcessInfo.processInfo.environment["SUMMIT_CORE_DB"] == nil))
        library.undoManager = undoManager
        playlists.undoManager = undoManager
        if snapshot { player.publishesNowPlaying = false }
        library.onPayload.append { [weak playlists] p in playlists?.apply(p) }
    }

    /// Connect: check the server, load the library, keep watching the connection.
    func start() async {
        await startCore()
        if core.isOn { _ = await server.check(); await loadLibrary() } else if await server.check() { await loadLibrary() }
        guard !snapshot else { await pollPending(); await pollDevices(); return }
        server.startPolling()
        startPolling()
        // When the service comes back, load what's missing.
        Task { [weak self] in
            while let self, !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                if self.server.isOnline || self.core.isOn, !self.library.state.isLoaded, self.library.state != .loading { await self.loadLibrary() }
            }
        }
    }

    func showTrackInfo(_ index: Int) { trackInfoIndex = index }

    /// While the core opens / imports / loads: what the loading screen says (nil = no core).
    var coreLoadingText: String? {
        switch core.phase {
        case .off: return nil
        case .importing: return L("core.importing", en: "Importing your library into Summit's own database (first launch, a few seconds)…", ja: "ライブラリを読み込んでいます（初回のみ）…")
        case .opening: return L("core.opening", en: "Opening your library…", ja: "ライブラリを開いています…")
        case .ready: return library.state.isLoaded ? nil : L("loading") + "…"
        case .failed: return nil
        }
    }

    /// Open Summit's own database (first run: import a copy of the old one), install it as the stores' data
    /// source, and start the phone bridge.
    func startCore() async {
        await core.start(api: api)
        if case .failed(let m) = core.phase {
            toasts.error(L("core.failed", en: "Summit's library database didn't open (\(m)). Using the Summit helper for now.", ja: nil))
        }
        guard let backend = core.backend else { return }
        core.onLibraryChanged = { [weak self] in Task { await self?.loadLibrary() } }
        let bridge = HelperBridge(backend: backend)
        bridge.onCoreChanged = { [weak self] in Task { await self?.loadLibrary() } }
        backend.onLocalEdit = { _ in Task { @MainActor in bridge.localEdit() } }
        self.bridge = bridge
        if !snapshot { bridge.start() }
        if core.importedThisLaunch {
            toasts.show(L("core.imported", en: "Summit now runs on its own library database. Your library was imported; details in Settings › Library database.",
                          ja: "Summit は独自のライブラリ データベースで動くようになりました。詳細は 設定 › ライブラリ データベース。"))
        }
    }

    /// Background polling: sync devices (8 s), pending files / update progress (1.5 s while running, else 30 s),
    /// playlists edited on the phone (20 s, and when the window becomes key).
    func startPolling() {
        Task { [weak self] in
            while let self, !Task.isCancelled, self.syncAvailable {
                if self.server.isOnline { await self.pollDevices() }
                try? await Task.sleep(for: .seconds(8))
            }
        }
        Task { [weak self] in
            while let self, !Task.isCancelled {
                if self.server.isOnline { await self.pollPending() }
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
        do { syncDevices = try await api.syncDeviceList() }
        catch let e as SummitError { if case .http(403, _) = e { syncAvailable = false; syncDevices = [] } }
        catch {}
    }

    func pollPending() async {
        let wasRunning = pending?.job.running == true
        guard let p = try? await api.pending() else { return }
        pending = p
        if wasRunning && !p.job.running { updateFinished = true }
    }

    /// Playlists changed on the phone: replace ours when the server's differ (only when no local edit is in flight).
    func pickUpPlaylistEdits() async {
        guard server.isOnline, playlists.state.isLoaded else { return }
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
        if await server.check() || core.isOn { await loadLibrary() }
    }

    /// File › New Playlist: create one (from the selection when given) and open it.
    func newPlaylist(ids: [String] = [], name: String = "New Playlist", folder: Int? = nil) async {
        if let id = await playlists.create(name: name, ids: ids, folder: folder) {
            router.go(.playlists, String(id))
        }
    }
}
