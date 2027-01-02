import AppKit
import Observation
import SummitKit
import SummitUI
import simd

/// Hover state, separate so a moving pointer re-renders only the tooltip.
@MainActor @Observable
final class MapHover {
    var index: Int?
    var point: CGPoint = .zero
}

enum MapTab: String { case track, selection }
enum MapSelKind: String { case none, lasso, search, playlist }

/// The map screen's state. One per window, kept alive while you visit other screens (so coming back is instant and
/// the GPU state survives). Everything heavy runs in `MapEngine`; this decides what to show.
@MainActor @Observable
final class MapModel {
    // MARK: dependencies
    @ObservationIgnored private(set) unowned var app: AppModel
    @ObservationIgnored let engine: MapEngine?
    @ObservationIgnored private(set) lazy var canvas: MapCanvasView? = engine.map { e in
        let v = MapCanvasView(engine: e, snapshot: app.snapshot)
        v.delegate = self
        return v
    }
    let hover = MapHover()
    private var library: LibraryStore { app.library }
    private var player: PlayerStore { app.player }
    private var playlists: PlaylistStore { app.playlists }
    private var router: Router { app.router }
    private var toasts: ToastCenter { app.toasts }

    // MARK: preferences (persisted like the web's localStorage keys)
    var space: String = "combined"
    var threeD: Bool = false { didSet { save("summit.3d", threeD) } }
    var colorMode: MapColorMode = .cluster
    var showFamilies = true { didSet { saveLabels() } }
    var showSubs = true { didSet { saveLabels() } }
    var similarN: Int = 25 { didSet { save("summit.similarN", similarN) } }
    var panelWidth: Double = 380 { didSet { save("summit.map.panel", panelWidth) } }
    var panelCollapsed = false { didSet { save("summit.map.nopanel", panelCollapsed) } }
    var helpHidden = false { didSet { save("summit.map.helpHidden", helpHidden) } }
    var lassoTool = false
    /// Small window (set by the screen): the panel waits as a strip until a track is open or something is selected.
    var compact = false
    /// The user opened the panel in a small window (keeps it open while empty).
    var panelOpened = false
    /// The panel shows as the thin strip.
    var panelHidden: Bool { panelCollapsed || (compact && !panelOpened && current == nil && selKind == .none) }

    // MARK: state
    var tab: MapTab = .track
    var current: Int?
    var neighbours: [Int] = []
    var loadingNeighbours = false
    var selection: [Int] = [] { didSet { selectionClustersCache = nil } }
    var selKind: MapSelKind = .none
    var selName = ""
    var selPlaylist: String?
    var searching = false
    /// Rows selected in the panel's tables (ringed yellow on the map).
    var panelRows: Set<String> = [] { didSet { markPanelRows() } }
    private(set) var taxonomy = MapTaxonomy(clusters: [], families: [])
    /// Names given in this session (the server has them too); keyed by space.
    private var familyNames: [String: [Int: String]] = [:]
    private var clusterNames: [String: [Int: String]] = [:]
    var showPerf = false
    var perfText = ""
    private(set) var revision = -1

    @ObservationIgnored private var selectionClustersCache: [(c: Int, n: Int)]?
    @ObservationIgnored private var neighbourCache: [String: [Int]] = [:]
    @ObservationIgnored private var labelBuild = 0
    @ObservationIgnored private var history: [Int: Snap] = [:]
    @ObservationIgnored private var nextToken = 1
    @ObservationIgnored private var appliedParam: String?
    @ObservationIgnored private var perfTimer: Timer?
    @ObservationIgnored private var neighbourTask: Task<Void, Never>?
    @ObservationIgnored private var lastAudition: Int?
    @ObservationIgnored private let persist: Bool

    struct Snap {
        var tab: MapTab, current: Int?, selection: [Int], selKind: MapSelKind, selName: String, selPlaylist: String?
        var space: String, camera: MapCamera?
    }

    // MARK: lifetime

    /// [sw-bugs] Held by its app model, not by a table of addresses: that kept every map ever made, and a new app model at
    /// a freed one's address got the old map, whose `app` was gone (a crash in its idle warm-up).
    nonisolated(unsafe) private static var key = 0
    static func shared(for app: AppModel) -> MapModel {
        if let m = objc_getAssociatedObject(app, &key) as? MapModel { return m }
        let m = MapModel(app: app)
        objc_setAssociatedObject(app, &key, m, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return m
    }

    init(app: AppModel) {
        self.app = app
        engine = MapEngine()
        persist = !app.snapshot
        let d = UserDefaults.standard
        if persist {
            space = d.string(forKey: "summit.space") ?? "combined"
            threeD = d.bool(forKey: "summit.3d")
            if let l = d.dictionary(forKey: "summit.labels") as? [String: Bool] { showFamilies = l["fam"] ?? true; showSubs = l["sub"] ?? true }
            similarN = d.object(forKey: "summit.similarN") as? Int ?? 25
            panelWidth = d.object(forKey: "summit.map.panel") as? Double ?? 380
            panelCollapsed = d.bool(forKey: "summit.map.nopanel")
            helpHidden = d.bool(forKey: "summit.map.helpHidden")
        }
        let env = ProcessInfo.processInfo.environment
        if env["SUMMIT_MAP_PERF"] != nil { showPerf = true }
        if !app.snapshot {
            MemoryPressureController.shared.registerTrimHandler { [weak self] in
                self?.trimMemory()
            }
        }
    }

    /// Release cached map neighbour lookups, history snapshots, and optional GPU buffers under memory pressure.
    func trimMemory() {
        neighbourCache = [:]
        history = [:]
        selectionClustersCache = nil
        engine?.trimMemory()
    }

    private func save(_ key: String, _ v: Any) { if persist { UserDefaults.standard.set(v, forKey: key) } }
    private func saveLabels() { if persist { UserDefaults.standard.set(["fam": showFamilies, "sub": showSubs], forKey: "summit.labels") }; relabel() }

    var spaceData: Space? { library.spaces[space] }
    var hasLayout: Bool { spaceData.map { $0.x.count == library.tracks.count && !$0.x.isEmpty } ?? false }
    var has3D: Bool { spaceData?.xyz != nil }

    // MARK: loading

    /// Called when the screen appears and whenever the library reloads.
    func sync() {
        if aheadStage != nil { finishAhead(); return }   // [aksearch] a stepped first sync still running: finish it now
        guard library.state.isLoaded, revision != library.revision else { return }
        let first = revision < 0
        syncStart(first)
        guard let sp = spaceData, hasLayout, let engine else { return }
        engine.setPositions(x: sp.x, y: sp.y, xyz: sp.xyz, animate: !first)
        if threeD && !engine.set3D(true, animate: false) { threeD = false }
        recolor(animate: !first)
        relabel()
        syncEnd(first)
    }
    private func syncStart(_ first: Bool) {
        if !first { followTracks() }
        revision = library.revision
        shownTracks = library.tracks
        if library.spaces[space] == nil { space = library.spaces[library.defaultSpace] != nil ? library.defaultSpace : library.spaceList.first?.key ?? space }
        neighbourCache = [:]
        rebuildTaxonomy()
    }
    /// The tracks everything here is numbered by (the library's at the last sync).
    @ObservationIgnored private var shownTracks: [Track] = []
    /// A library reload can move every row: the open track, the selection and the Back steps keep their songs.
    private func followTracks() {
        let old = shownTracks
        func now(_ i: Int) -> Int? { old.indices.contains(i) ? library.index(of: old[i].id) : nil }
        func now(_ a: [Int]) -> [Int] { a.compactMap { now($0) } }
        let c = current.flatMap { now($0) }
        if c != current { current = c }
        let n = c == nil ? [] : now(neighbours)
        if n != neighbours { neighbours = n }
        let s = now(selection)
        if s != selection { selection = s }
        lastAudition = lastAudition.flatMap { now($0) }
        history = history.mapValues { var h = $0; h.current = h.current.flatMap { now($0) }; h.selection = now(h.selection); return h }
    }
    private func syncEnd(_ first: Bool) {
        if first { engine?.fit(animate: false) }
        if let c = current, c >= library.tracks.count { current = nil; neighbours = [] }
        updateRings()
        updatePlaying()
        if selKind == .playlist { refreshPlaylistSelection() }
        if first { applyDemo() }
    }

    // [aksearch] The first sync while the screen is still hidden, as Prewarm steps of <= 4 ms: positions, colours
    // (worked out off the main thread), labels (atlas off the main thread), the rest. Shown meanwhile, or the library
    // changed: `sync()` finishes what is left at once.
    @ObservationIgnored private var aheadStage: Int?
    @ObservationIgnored private var aheadColors: [SIMD3<Float>]?
    func syncAhead() {
        guard aheadStage == nil, library.state.isLoaded, revision < 0 else { return }
        // [trims] Only with the names built off the main thread: something they depend on (genres, usually) changed
        // between the build and this step, and rebuilding them here cost 5.5-6 ms of main thread ("map sync start").
        // Build them again off main; that schedules this step again.
        guard preparedNames?.key == taxonomyKey() else { prepareAhead(); return }
        syncStart(true)
        guard hasLayout, engine != nil else { syncEnd(true); return }
        aheadStage = 0
        aheadStep()
    }
    private func aheadStep() {
        Prewarm.next("map sync \(aheadStage ?? -1)") { [weak self] in self?.runAheadStage() }
    }
    private func runAheadStage() {
        guard let stage = aheadStage else { return }
        guard revision == library.revision, let sp = spaceData, let engine else { finishAhead(); return }
        switch stage {
        case 0:
            engine.setPositions(x: sp.x, y: sp.y, xyz: sp.xyz, animate: false)
            if threeD && !engine.set3D(true, animate: false) { threeD = false }
            // The colours over every track, off the main thread; the next stage waits for them.
            let tax = taxonomy, mode = colorMode, tracks = library.tracks
            nonisolated(unsafe) weak var me = self
            DispatchQueue.global(qos: .userInitiated).async {
                let cols = tax.colors(mode: mode, space: sp, tracks: tracks)
                RunLoop.main.perform(inModes: [.common]) { MainActor.assumeIsolated {
                    guard let me, me.aheadStage == 1 else { return }
                    guard me.colorMode == mode, me.revision == me.library.revision else { me.finishAhead(); return }
                    me.aheadColors = cols
                    me.aheadStep()
                } }
            }
            aheadStage = 1
            return
        case 1:
            if let cols = aheadColors, selection.isEmpty {
                engine.setStyle(colors: cols, alpha: nil, sizes: nil, animate: false)
                engine.setSelectionMarks(selection)
            } else { recolor(animate: false) }
            aheadColors = nil
            aheadStage = 2
        case 2:
            relabel()
            aheadStage = 3
        default:
            aheadStage = nil
            syncEnd(true)
            return
        }
        aheadStep()
    }
    private func finishAhead() {
        guard let stage = aheadStage else { return }
        aheadStage = nil; aheadColors = nil
        guard let sp = spaceData, let engine else { return }
        if revision != library.revision { revision = -1; sync(); return }   // the library changed meanwhile: a full first sync
        if stage <= 0 {
            engine.setPositions(x: sp.x, y: sp.y, xyz: sp.xyz, animate: false)
            if threeD && !engine.set3D(true, animate: false) { threeD = false }
        }
        if stage <= 1 { recolor(animate: false) }
        if stage <= 2 { relabel() }
        syncEnd(true)
    }

    private func rebuildTaxonomy() {
        selectionClustersCache = nil
        let key = taxonomyKey()
        if let p = preparedNames, p.key == key { preparedNames = nil; taxonomy = p.taxonomy; return }   // built off main
        preparedNames = nil
        let names = ClusterNames.make(library, space: space, familyNames: familyNames[space] ?? [:],
                                      clusterNames: clusterNames[space] ?? [:], region: MapStr.region)
        taxonomy = MapTaxonomy(names: names, clusters: library.clusters[space] ?? [])
    }

    // [aksearch] The first sync names every region (ClusterNames over every track: ~13 ms on the main thread, in the
    // first show's frame). Built ahead while the screen is hidden: the names are worked out off the main thread and
    // the first sync picks them up if nothing they depend on changed meanwhile.
    @ObservationIgnored private var preparedNames: (key: String, taxonomy: MapTaxonomy)?
    @ObservationIgnored private var preparing = false
    private func taxonomyKey() -> String {
        "\(library.revision)|\(space)|\(TrackGenres.shared.revision)|\(MapStr.region)|\(familyNames[space] ?? [:])|\(clusterNames[space] ?? [:])"
    }
    func prepareAhead() {
        guard library.state.isLoaded, revision != library.revision, !preparing else { return }
        if library.spaces[space] == nil { space = library.spaces[library.defaultSpace] != nil ? library.defaultSpace : library.spaceList.first?.key ?? space }
        let genres = TrackGenres.shared
        genres.ensure(library)
        let key = taxonomyKey()
        let clusters = library.clusters[space] ?? [], families = library.families[space] ?? []
        let trackClusters = library.spaces[space]?.c ?? [], tracks = library.tracks, byID = genres.byID
        let fam = familyNames[space] ?? [:], cl = clusterNames[space] ?? [:], region = MapStr.region
        preparing = true
        nonisolated(unsafe) weak var me = self   // only touched back on the main thread
        DispatchQueue.global(qos: .utility).async {
            let names = ClusterNames(clusters: clusters, families: families, trackClusters: trackClusters,
                                     trackGenres: tracks.map { byID[$0.id] }, familyNames: fam, clusterNames: cl, region: region)
            let tax = MapTaxonomy(names: names, clusters: clusters)   // [aksearch] the taxonomy too (5 ms in "map sync start")
            // Back on the main run loop in common modes (a main-queue hop waits out nested run loops and tracking).
            RunLoop.main.perform(inModes: [.common]) { MainActor.assumeIsolated {
                guard let self = me else { return }
                self.preparing = false
                guard self.taxonomyKey() == key else { self.prepareAhead(); return }   // genres arrived meanwhile: again
                self.preparedNames = (key, tax)
                // The rest of the first sync (positions, colours, labels) as an idle step, while still hidden.
                Prewarm.next("map sync start") { [weak self] in self?.syncAhead() }
            }
            }
        }
    }

    /// Track genres arrived (or the language changed): rename the regions.
    func namesChanged() {
        guard revision >= 0 else { prepareAhead(); return }
        applyNames()
    }

    // MARK: controls

    func setSpace(_ s: String) {
        guard s != space, let sp = library.spaces[s], let engine else { return }
        space = s
        save("summit.space", s)
        rebuildTaxonomy()
        engine.setPositions(x: sp.x, y: sp.y, xyz: sp.xyz)
        if threeD && !engine.set3D(true) { threeD = false }
        recolor()
        relabel()
        engine.fit()
        if let c = current { loadNeighbours(c, play: false) }
    }

    func toggle3D() {
        guard let engine else { return }
        if !threeD && !has3D { toasts.show(MapStr.no3D); return }
        threeD.toggle()
        if !engine.set3D(threeD) { threeD = false }
    }

    func setColorMode(_ m: MapColorMode) { colorMode = m; recolor(); relabel() }

    func recolor(animate: Bool = true) {
        guard let sp = spaceData, let engine else { return }
        let cols = taxonomy.colors(mode: colorMode, space: sp, tracks: library.tracks)
        var alpha: [Float]?, sizes: [Float]?
        if !selection.isEmpty {
            var a = [Float](repeating: 0.13, count: cols.count), z = [Float](repeating: 1, count: cols.count)
            for i in selection where i < a.count { a[i] = 1; z[i] = 1.5 }
            alpha = a; sizes = z
        }
        engine.setStyle(colors: cols, alpha: alpha, sizes: sizes, animate: animate)
        engine.setSelectionMarks(selection)
    }

    func relabel() {
        guard let sp = spaceData, let engine else { return }
        labelBuild += 1
        let gen = labelBuild
        let fonts = MapLabelAtlas.Fonts.current()
        let scale = canvas?.window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        let tax = taxonomy, fam = showFamilies, sub = showSubs, mode = colorMode
        // Deterministic (built here, at once) only for a screenshot of the map itself. [int] A snapshot of another screen
        // (launch-gate's `--snapshot perform`) warms the map like the app does: off the main thread, or "map sync 2"
        // costs its 18-23 ms of main thread there.
        if app.snapshot && router.screen == .map {
            let specs = MapLabels.specs(space: sp, taxonomy: tax, families: fam, subs: sub, mode: mode)
            engine.setLabels(specs, atlas: MapLabelAtlas.build(specs, fonts: fonts, scale: 2))
            canvas?.refreshSnapshot()
            return
        }
        // [aksearch] The label specs (every track grouped by region: 18-23 ms in "map sync 2") and the atlas off the
        // main thread; back through the run loop in common modes (a main-queue hop waits out nested run loops).
        nonisolated(unsafe) weak var me = self
        DispatchQueue.global(qos: .userInitiated).async {
            let specs = MapLabels.specs(space: sp, taxonomy: tax, families: fam, subs: sub, mode: mode)
            let atlas = MapLabelAtlas.build(specs, fonts: fonts, scale: scale)
            RunLoop.main.perform(inModes: [.common]) { MainActor.assumeIsolated {
                guard let me, me.labelBuild == gen else { return }
                engine.setLabels(specs, atlas: atlas)
            } }
        }
    }

    func fitAll() { engine?.fit() }
    func zoom(_ f: Float) { engine?.zoom(by: f, at: nil, direct: false) }
    func frameSelection() { if !selection.isEmpty { engine?.fit(idxs: selection) } }

    // MARK: track / neighbours

    func track(_ i: Int) -> Track? { library.track(at: i) }

    /// Click a star: open it in the Track tab, ring it and its neighbours, play it with them queued.
    func open(_ i: Int, play: Bool, push: Bool = true) {
        let apply = {
            self.current = i
            self.tab = .track
            self.neighbours = self.neighbourCache[self.cacheKey(i)] ?? []
            self.updateRings()
        }
        if push { navigate(apply) } else { apply() }
        if play, let t = track(i) {
            player.play(ids: [t.id] + neighbours.compactMap { track($0)?.id }, label: MapStr.similarTo(t.title))
        }
        loadNeighbours(i, play: play)
    }

    private func cacheKey(_ i: Int) -> String { "\(space):\(i):\(similarN)" }

    func loadNeighbours(_ i: Int, play: Bool) {
        neighbourTask?.cancel()
        let key = cacheKey(i)
        if let c = neighbourCache[key] { neighbours = c; updateRings(); return }
        loadingNeighbours = true
        let k = similarN, sp = space, api = app.api
        neighbourTask = Task { [weak self] in
            do {
                let n = try await api.neighbors(of: i, k: k, space: sp)
                guard let self, !Task.isCancelled else { return }
                self.neighbourCache[key] = n
                self.loadingNeighbours = false
                guard self.current == i else { return }
                self.neighbours = n
                self.updateRings()
                // Queue them behind the track that's already playing (it started instantly).
                if play, let id = self.track(i)?.id, self.player.queue == [id] {
                    self.player.addToQueue(n.compactMap { self.track($0)?.id })
                }
            } catch {
                guard let self, !Task.isCancelled else { return }
                self.loadingNeighbours = false
                if !(error is CancellationError) { self.toasts.error(error, prefix: MapStr.couldntNeighbours) }
            }
        }
    }

    func setSimilarN(_ n: Int) {
        similarN = n
        if let c = current { loadNeighbours(c, play: false) }
    }

    func updateRings() { engine?.setRings(open: current, neighbours: neighbours) }

    func updatePlaying() {
        let i = player.currentID.flatMap { library.index(of: $0) }
        engine?.setPlaying(i, playing: player.isPlaying)
    }

    private func markPanelRows() {
        engine?.setSelectedRows(panelRows.compactMap { library.index(of: $0) })
    }

    /// Play / pause the open track (keeps the neighbours queue).
    func playCurrent() {
        guard let c = current, let t = track(c) else { return }
        if player.currentID == t.id { player.toggle() } else { player.play(ids: [t.id] + neighbours.compactMap { track($0)?.id }, label: MapStr.similarTo(t.title)) }
    }

    /// Double-click / "Show on map": centre on a track and open it.
    func goTo(_ i: Int, push: Bool = true) {
        open(i, play: false, push: push)
        engine?.centerOn(i)
    }

    // MARK: selection

    func select(_ idxs: [Int], kind: MapSelKind, name: String = "", playlist: String? = nil, add: Bool = false) {
        navigate {
            if add && self.selKind == kind {
                var seen = Set(self.selection)
                self.selection += idxs.filter { seen.insert($0).inserted }
            } else {
                self.selection = idxs
            }
            self.selKind = idxs.isEmpty && !add ? .none : kind
            self.selName = name
            self.selPlaylist = playlist
            self.tab = .selection
        }
        recolor()
    }

    func clearSelection(push: Bool = true) {
        guard !selection.isEmpty || selKind != .none else { return }
        let apply = { self.selection = []; self.selKind = .none; self.selName = ""; self.selPlaylist = nil }
        if push { navigate(apply) } else { apply() }
        recolor()
    }

    var selectionLabel: String {
        switch selKind {
        case .lasso: return MapStr.lasso
        case .search: return MapStr.search(selName)
        case .playlist: return selName
        case .none: return ""
        }
    }

    /// Tracks of the selection per sub-cluster, most first. Cached per selection (and space / names): the panel
    /// re-renders often while a lasso grows.
    var selectionClusters: [(c: Int, n: Int)] {
        if let c = selectionClustersCache { return c }
        guard let sp = spaceData else { return [] }
        var counts: [Int: Int] = [:]
        for i in selection where i < sp.c.count { counts[sp.c[i], default: 0] += 1 }
        let r = counts.sorted { $0.value != $1.value ? $0.value > $1.value : $0.key < $1.key }.map { (c: $0.key, n: $0.value) }
        selectionClustersCache = r
        return r
    }

    var selectionIDs: [String] { selection.compactMap { track($0)?.id } }

    /// The Summit playlist on show, when it can be edited here.
    var editablePlaylist: Playlist? {
        guard selKind == .playlist, let s = selPlaylist, let id = Int(s), let p = playlists.playlist(id), p.kind == "playlist" else { return nil }
        return p
    }

    func showPlaylist(_ id: String, push: Bool = true) {
        if let n = Int(id), let p = playlists.playlist(n) {
            let idx = p.ids.compactMap { library.index(of: $0) }
            if push { select(idx, kind: .playlist, name: p.name, playlist: id) } else { setSel(idx, .playlist, p.name, id) }
        } else if let rb = playlists.rbPlaylists.first(where: { $0.id == id }) {
            let idx = rb.ids.compactMap { library.index(of: $0) }
            if push { select(idx, kind: .playlist, name: rb.name, playlist: id) } else { setSel(idx, .playlist, rb.name, id) }
        }
    }

    private func setSel(_ idx: [Int], _ k: MapSelKind, _ name: String, _ pl: String?) {
        selection = idx; selKind = k; selName = name; selPlaylist = pl; tab = .selection
        recolor()
    }

    /// The playlist on show may have gained, lost or reordered tracks (here or on another device).
    func refreshPlaylistSelection() {
        guard selKind == .playlist, let id = selPlaylist else { return }
        var ids: [String]?
        if let n = Int(id) { ids = playlists.playlist(n)?.ids } else { ids = playlists.rbPlaylists.first { $0.id == id }?.ids }
        guard let ids else { return }
        let idx = ids.compactMap { library.index(of: $0) }
        if idx != selection { selection = idx; recolor() }
    }

    /// Reorder rows of the editable playlist on show. Tracks not on the map keep their place at the end.
    func reorderPlaylist(_ from: IndexSet, _ to: Int) {
        guard let p = editablePlaylist else { return }
        var order = selectionIDs
        order.move(fromOffsets: from, toOffset: to)
        let offMap = p.ids.filter { library.index(of: $0) == nil }
        playlists.setTracks(p.id, order + offMap, action: "Reorder")
    }

    func removeFromPlaylist(_ ids: Set<String>) {
        guard let p = editablePlaylist else { return }
        playlists.remove(trackIDs: ids, from: p.id)
    }

    @ObservationIgnored private var searchRun = 0
    /// Search (the top bar's field while the Map is open, or a "search:<q>" route) and highlight the results.
    /// `push: false` (from a route) doesn't add a Back step: the route already is one.
    /// Only the newest search counts: the answer of an older one may come later.
    func runSearch(_ q: String, push: Bool = true) {
        let q = q.trimmingCharacters(in: .whitespacesAndNewlines)
        searchRun += 1
        let run = searchRun
        guard !q.isEmpty else { searching = false; if selKind == .search { clearSelection(push: push) }; return }
        searching = true
        Task {
            defer { if run == searchRun { searching = false } }
            do {
                let rev = library.revision
                var hits = try await library.search(q, mode: app.searchMode, limit: app.searchCount)
                if library.revision != rev {   // the rows moved while it searched: its row numbers are the old ones
                    hits = try await library.search(q, mode: app.searchMode, limit: app.searchCount)
                }
                guard run == searchRun else { return }
                let idx = hits.map(\.i).filter { $0 < library.tracks.count }
                if push { select(idx, kind: .search, name: q) } else { setSel(idx, .search, q, nil) }
                if hits.isEmpty { toasts.show(MapStr.noResults) }
                if panelCollapsed { panelCollapsed = false }
            } catch {
                guard run == searchRun else { return }
                toasts.error(error, prefix: MapStr.couldntSearch)
            }
        }
    }

    // MARK: renaming

    func rename(family f: Int, to name: String) {
        let n = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !n.isEmpty, n != taxonomy.familyName(f) else { return }
        familyNames[space, default: [:]][f] = n
        applyNames()
        let sp = space
        Task {
            do { try await app.api.renameCluster(space: sp, cluster: f, label: n, level: "family"); toasts.show(MapStr.familyRenamed) } catch {
                familyNames[sp]?[f] = nil; applyNames(); toasts.error(error, prefix: MapStr.couldntRename)
            }
        }
    }

    func rename(cluster c: Int, to name: String) {
        let n = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !n.isEmpty, n != taxonomy.leafName(c) else { return }
        clusterNames[space, default: [:]][c] = n
        applyNames()
        let sp = space
        Task {
            do { try await app.api.renameCluster(space: sp, cluster: c, label: n, level: "cluster"); toasts.show(MapStr.groupRenamed) } catch {
                clusterNames[sp]?[c] = nil; applyNames(); toasts.error(error, prefix: MapStr.couldntRename)
            }
        }
    }

    private func applyNames() { rebuildTaxonomy(); relabel() }

    /// Ask for a new name (from the map's right-click menu on a label).
    func promptRename(_ spec: MapLabelSpec) {
        let alert = NSAlert()
        alert.messageText = MapStr.renameTitle
        alert.informativeText = MapStr.renameFamilyInfo
        let field = NSTextField(string: spec.text)
        field.frame = NSRect(x: 0, y: 0, width: 260, height: 24)
        alert.accessoryView = field
        alert.addButton(withTitle: MapStr.save)
        alert.addButton(withTitle: MapStr.cancel)
        alert.window.initialFirstResponder = field
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        if let f = spec.family, spec.big || spec.cluster == nil || !taxonomy.isSplit(f) { rename(family: f, to: field.stringValue) }
        else if let c = spec.cluster { rename(cluster: c, to: field.stringValue) }
    }

    // MARK: playlists

    /// Playlists you can add to (not flows, not rekordbox's read-only ones).
    var addablePlaylists: [Playlist] {
        playlists.playlists.filter { $0.kind != "flow" }.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    func add(_ ids: [String], to p: Playlist) { playlists.add(ids, to: p.id) }

    func newPlaylist(_ ids: [String], name: String? = nil) {
        Task { _ = await playlists.create(name: name ?? MapStr.newPlaylist, ids: ids) }
    }

    func saveSelectionAsPlaylist() {
        let alert = NSAlert()
        alert.messageText = MapStr.savePlaylist
        alert.informativeText = MapStr.playlistName
        let field = NSTextField(string: selKind == .search ? selName : selKind == .playlist ? selName : MapStr.newPlaylist)
        field.frame = NSRect(x: 0, y: 0, width: 260, height: 24)
        alert.accessoryView = field
        alert.addButton(withTitle: MapStr.save)
        alert.addButton(withTitle: MapStr.cancel)
        alert.window.initialFirstResponder = field
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let name = field.stringValue.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty else { return }
        let ids = selectionIDs
        Task { if await playlists.create(name: name, ids: ids) != nil { toasts.show(MapStr.saved(name)) } }
    }

    func explore(_ i: Int) {
        guard let t = track(i) else { return }
        router.go(.tree, "track:\(t.index)")
    }

    // MARK: history (Back / Forward)

    /// Make a state change a step in Back / Forward: the view being left keeps its camera.
    func navigate(_ change: () -> Void) {
        if let p = router.route.param, p.hasPrefix("view:"), let n = Int(p.dropFirst(5)) {
            history[n] = snap()
        } else if router.screen == .map {
            let n = nextToken; nextToken += 1
            history[n] = snap()
            router.replaceParam("view:\(n)")
            appliedParam = "view:\(n)"
        }
        change()
        guard router.screen == .map else { return }
        let n = nextToken; nextToken += 1
        history[n] = snap()
        appliedParam = "view:\(n)"
        router.go(.map, "view:\(n)")
    }

    private func snap() -> Snap {
        Snap(tab: tab, current: current, selection: selection, selKind: selKind, selName: selName, selPlaylist: selPlaylist,
             space: space, camera: engine?.view())
    }

    /// The route's parameter changed (Back / Forward, or "Show on map" from another screen).
    func handleRoute(_ param: String?) {
        guard let param, param != appliedParam else { return }
        appliedParam = param
        if param.hasPrefix("view:"), let n = Int(param.dropFirst(5)) {
            guard let s = history[n] else { return }
            tab = s.tab; current = s.current; selection = s.selection; selKind = s.selKind; selName = s.selName; selPlaylist = s.selPlaylist
            if selKind == .playlist { refreshPlaylistSelection() }
            neighbours = current.flatMap { neighbourCache[cacheKey($0)] } ?? []
            if let c = current { loadNeighbours(c, play: false) }
            recolor()
            updateRings()
            if s.space == space, let cam = s.camera { engine?.setView(cam) }
        } else if param.hasPrefix("search:") {
            // "Show on map" for a search (Library / Search): run it and highlight the results like the top search.
            runSearch(String(param.dropFirst(7)), push: false)
        } else if param.hasPrefix("playlist:") {
            // "Show on map" for a whole playlist (Playlists screen): highlight its tracks and frame them.
            showPlaylist(String(param.dropFirst(9)), push: false)
            if panelCollapsed { panelCollapsed = false }
            if !selection.isEmpty { engine?.fit(idxs: selection) }
        } else {
            // "track:<index>" (shell convention), or a track id.
            let v = param.hasPrefix("track:") ? String(param.dropFirst(6)) : param
            let idx = Int(v).flatMap { $0 >= 0 && $0 < library.tracks.count ? $0 : nil } ?? library.index(of: v)
            if let i = idx { goTo(i, push: false); if panelCollapsed { panelCollapsed = false } }
        }
    }

    // MARK: perf HUD

    func setPerfHUD(_ on: Bool) {
        showPerf = on
        perfTimer?.invalidate()
        guard on, let engine else { return }
        engine.stats.reset()
        perfTimer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.perfText = "\(MapFrameStats.maxFPSCache) Hz · " + engine.stats.summary().text
                if ProcessInfo.processInfo.environment["SUMMIT_MAP_PERF"] != nil { print("map perf: \(self.perfText)") }
            }
        }
    }

    // MARK: snapshot / bench demo (SUMMIT_MAP_DEMO=3d,open,zoom,hover,lasso,nolabels,search=…,space=…,bench)

    private func applyDemo() {
        guard let demo = ProcessInfo.processInfo.environment["SUMMIT_MAP_DEMO"], let engine else { return }
        let parts = demo.split(separator: ",").map(String.init)
        for p in parts {
            if p.hasPrefix("space="), library.spaces[String(p.dropFirst(6))] != nil {
                space = String(p.dropFirst(6)); revision = -1; sync(); return applyDemoRest(parts.filter { !$0.hasPrefix("space=") })
            }
        }
        applyDemoRest(parts)
        _ = engine
    }

    private func applyDemoRest(_ parts: [String]) {
        guard let engine else { return }
        if parts.contains("3d") { threeD = true; engine.set3D(true, animate: false); engine.fit(animate: false) }
        if parts.contains("2d") { threeD = false; engine.set3D(false, animate: false) }
        if parts.contains("nopanel") { panelCollapsed = true }
        if parts.contains("panel") { panelCollapsed = false }
        if parts.contains("nolabels") { showFamilies = false; showSubs = false }
        if parts.contains("lasso"), let sp = spaceData {
            let fam = sp.f.first ?? 0
            setSel(sp.f.indices.filter { sp.f[$0] == fam }, .lasso, "", nil)
        }
        if let s = parts.first(where: { $0.hasPrefix("search=") }) { runSearch(String(s.dropFirst(7))) }
        if parts.contains("open") || parts.contains("hover"), let sp = spaceData {
            // A track near the middle of the largest family.
            let fam = 0
            let idx = sp.f.indices.filter { sp.f[$0] == fam }
            let cx = idx.map { sp.x[$0] }.reduce(0, +) / Float(max(idx.count, 1)), cy = idx.map { sp.y[$0] }.reduce(0, +) / Float(max(idx.count, 1))
            let i = idx.min { pow(sp.x[$0] - cx, 2) + pow(sp.y[$0] - cy, 2) < pow(sp.x[$1] - cx, 2) + pow(sp.y[$1] - cy, 2) } ?? 0
            current = i; tab = .track
            loadNeighbours(i, play: false)
            if parts.contains("zoom") { engine.centerOn(i, zoom: 2.2, animate: false) }
            if parts.contains("hover") {
                let h = idx.first { $0 != i } ?? i
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(300))
                    if let p = engine.screenPoint(of: h) { hover.index = h; hover.point = p; engine.setHover(h) }
                    canvas?.refreshSnapshot()
                }
            }
        }
        if parts.contains("bench") {
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(200))
                if let sp = library.spaces[space == "clap" ? "effnet" : "clap"] { engine.setPositions(x: sp.x, y: sp.y, xyz: sp.xyz) }
                let r = engine.benchmark(frames: 360)
                func pct(_ a: [Double], _ p: Double) -> Double { let s = a.sorted(); return s.isEmpty ? 0 : s[min(Int(Double(s.count) * p), s.count - 1)] }
                print(String(format: "map bench: %d points, %d labels, shader compile %.0f ms · CPU encode p50 %.3f p95 %.3f max %.3f ms · GPU p50 %.3f p95 %.3f max %.3f ms (%d frames, %.0fx%.0f pt @%.0fx)",
                             library.tracks.count, engine.labelSpecs.count, engine.compileMs,
                             pct(r.cpu, 0.5), pct(r.cpu, 0.95), r.cpu.max() ?? 0, pct(r.gpu, 0.5), pct(r.gpu, 0.95), r.gpu.max() ?? 0,
                             r.cpu.count, engine.viewSize.width, engine.viewSize.height, canvas?.snapshotScale ?? 2))
                let t0 = CACurrentMediaTime()
                let p = engine.projected()
                let projMs = (CACurrentMediaTime() - t0) * 1000
                let t1 = CACurrentMediaTime()
                for _ in 0..<100 { _ = MapGeometry.pick(p, at: SIMD2(300, 300), radius: 14) }
                let pickMs = (CACurrentMediaTime() - t1) * 1000 / 100
                print(String(format: "map bench: CPU projection of all points %.3f ms, pick %.4f ms", projMs, pickMs))
                if let sp = spaceData { engine.setPositions(x: sp.x, y: sp.y, xyz: sp.xyz, animate: false) }
                // Live: the real display link (presented-frame intervals), animating for 3 s: space morph, 3D, orbit.
                engine.stats.reset()
                engine.kick()
                if let other = library.spaces[space == "clap" ? "effnet" : "clap"] { engine.setPositions(x: other.x, y: other.y, xyz: other.xyz) }
                engine.set3D(!engine.is3D)
                let live0 = CACurrentMediaTime()
                while CACurrentMediaTime() - live0 < 3 {
                    engine.orbit(dth: 0.01, dph: 0)
                    try? await Task.sleep(for: .milliseconds(8))
                }
                print("map live (\(MapFrameStats.maxFPSCache) Hz display): " + engine.stats.summary().text)
                canvas?.refreshSnapshot()
                if !app.snapshot { ProcessExit.leave(0) }
            }
        }
        canvas?.refreshSnapshot()
    }
}

// MARK: - canvas delegate

extension MapModel: MapCanvasDelegate {
    func canvasHover(_ i: Int?, at p: CGPoint, option: Bool) {
        if hover.index != i { hover.index = i }
        if i != nil { hover.point = p }
        // ⌥ + hover auditions the hovered track from its preview point.
        if option, let i, i != lastAudition, let t = track(i) {
            lastAudition = i
            player.audition(t.id)
        }
        if !option { lastAudition = nil }
    }

    func canvasClick(_ i: Int?, at p: CGPoint) {
        guard let i else { return }
        open(i, play: true)
    }

    func canvasDoubleClick(_ i: Int?, at p: CGPoint) {
        if let i { engine?.centerOn(i); if current != i { open(i, play: false, push: false) } } else { engine?.fit() }
    }

    func canvasLasso(_ idxs: [Int], add: Bool) {
        select(idxs, kind: .lasso, add: add)
        if panelCollapsed { panelCollapsed = false }
    }

    func canvasEscape() {
        if lassoTool { lassoTool = false; return }
        clearSelection()
    }

    func canvasNavigate(back: Bool) { if back { router.back() } else { router.forward() } }

    func canvasDragIDs(for i: Int) -> [String] {
        if selection.contains(i), selection.count > 1 { return selectionIDs }
        return track(i).map { [$0.id] } ?? []
    }

    func canvasTitles(for ids: [String]) -> String {
        guard let f = ids.first, let t = library.track(id: f) else { return "" }
        return ids.count > 1 ? "\(t.title) …" : "\(t.title) · \(t.artist)"
    }

    func canvasMenu(for i: Int?, label: MapLabelSpec?) -> NSMenu? {
        let m = NSMenu()
        m.autoenablesItems = false
        func item(_ title: String, _ symbol: String? = nil, _ run: @escaping @MainActor () -> Void) {
            let it = ClosureMenuItem(title: title, action: run)
            if let symbol { it.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil) }
            m.addItem(it)
        }
        if let i, let t = track(i) {
            let group = selection.contains(i) && selection.count > 1
            let ids = group ? selectionIDs : [t.id]
            let head = NSMenuItem(title: group ? MapStr.nTracksMenu(ids.count) : "\(t.title) · \(t.artist)", action: nil, keyEquivalent: "")
            head.isEnabled = false
            m.addItem(head)
            m.addItem(.separator())
            var extra: [TrackMenuItem] = [.action(MapStr.showDetails, symbol: "sidebar.right") { [weak self] in
                self?.open(i, play: false); if self?.panelCollapsed == true { self?.panelCollapsed = false }
            }]
            if let sp = spaceData, i < sp.c.count {
                let c = sp.c[i]
                extra.append(.action(MapStr.selectGroup, symbol: "circle.dashed") { [weak self] in
                    self?.select(sp.c.indices.filter { sp.c[$0] == c }, kind: .lasso)
                })
            }
            MapMenu.append(app.trackMenu(ids, extra: extra), to: m)
        } else {
            if let label {
                item(MapStr.renameNamed(label.text), "pencil") { [weak self] in self?.promptRename(label) }
                m.addItem(.separator())
            }
            item(MapStr.wholeMap, "arrow.down.right.and.arrow.up.left") { [weak self] in self?.fitAll() }
            if has3D { item(threeD ? "2D" : MapStr.threeD, "cube") { [weak self] in self?.toggle3D() } }
            if !selection.isEmpty { item(MapStr.clearSelection, "xmark.circle") { [weak self] in self?.clearSelection() } }
            #if DEBUG
            m.addItem(.separator())
            let perf = ClosureMenuItem(title: MapStr.frameTimes) { [weak self] in guard let self else { return }; self.setPerfHUD(!self.showPerf) }
            perf.state = showPerf ? .on : .off
            m.addItem(perf)
            #endif
        }
        return m
    }
}

/// Turns the shell's `[TrackMenuItem]` into an AppKit menu (the map pops menus itself: right-drag orbits).
@MainActor
enum MapMenu {
    static func append(_ items: [TrackMenuItem], to menu: NSMenu) {
        for it in items { menu.addItem(TrackMenuItem.nsMenuItem(it)) }   // [menus] lazy submenus, cached symbols
    }
}
