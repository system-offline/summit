import AppKit
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [aksearch] The Search screen in AppKit (ShellScreens .search): no SwiftUI anywhere in it. Same look and behaviour as
// SearchScreen (kept for AKSEARCH_LEGACY=1): names match as you type (off the main thread, stale answers dropped),
// the sound ("vibe") search runs 350 ms after typing stops or at once on Return; "similar:<i>" lists a track's
// nearest neighbours. Typing evaluates no SwiftUI body: the field's text reaches the router once typing pauses.

extension ShellScreens {
    static func registerSearch() {
        guard ProcessInfo.processInfo.environment["AKSEARCH_LEGACY"] == nil, !SearchViewController.legacy else { unregister(.search); return }
        register(.search) { app, router in SearchViewController(app: app, router: router) }
    }
}

@MainActor final class SearchViewController: NSViewController, ShellScreenController {
    /// Tests: show the SwiftUI SearchScreen (before / after screenshots).
    static var legacy = false
    let app: AppModel
    let router: Router
    private var library: LibraryStore { app.library }
    private var browse: BrowseModel { BrowseModel.shared }
    private var actions: LibraryActions { LibraryActions(model: app) }

    private let root = SearchRootView()
    private var observers: [ShellObservation] = []
    private var active = false

    // State
    private var query = ""
    private var names: BrowseModel.NameHits = ([], [])
    private var namesFor = "\u{0}"
    private var nameGen = 0
    private var vibe: [SearchHit] = []
    private var vibeBusy = false
    private var vibeFor = ""
    private var vibeOpts = ""
    private var vibeTask: Task<Void, Never>?
    private var seq = 0
    private var sim: [Int] = []
    private var simBusy = false
    private var simWaiting = false
    private var simKey = ""
    private var simTask: Task<Void, Never>?
    private var lastSubmitToken = 0
    private var lastFocusToken = 0

    init(app: AppModel, router: Router) {
        self.app = app
        self.router = router
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError() }

    override func loadView() {
        view = root
        root.build(self)
        lastSubmitToken = router.searchSubmitToken
        lastFocusToken = router.focusSearchToken
        query = router.searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        root.field.setText(router.searchQuery)
        observers = [
            ShellObservation(read: { [router] in _ = router.route }, apply: { [weak self] in self?.routeChanged() }),
            ShellObservation(read: { [router] in _ = router.searchSubmitToken; _ = router.focusSearchToken },
                             apply: { [weak self] in self?.tokensChanged() }),
            ShellObservation(read: { [router] in _ = router.searchQuery }, apply: { [weak self] in self?.externalQuery() }),
            ShellObservation(read: { [app] in _ = app.searchMode; _ = app.searchCount }, apply: { [weak self] in self?.optionsChanged() }),
            ShellObservation(read: { [app] in _ = app.library.revision; _ = BrowseModel.shared.showTags },
                             apply: { [weak self] in self?.libraryChanged() }),
            ShellObservation(read: { [app] in _ = app.player.currentID }, apply: { [weak self] in self?.playingChanged() }),
            ShellObservation(read: { _ = BrowseModel.shared.similarN; _ = UserDefaults.standard.string(forKey: "summit.space") },
                             apply: { [weak self] in self?.similarInputsChanged() }),
        ]
        render()
    }

    func shellScreenDidShow() {
        active = true
        root.busy.setActive(true)
        applyRoute(router.route.param)
        if router.route.param == nil, !query.isEmpty { router.replaceParam(SearchRoute.query(query)) }
        if query.isEmpty && seedIndex == nil { root.field.focus() }
        render()
    }
    func shellScreenDidHide() {
        active = false
        root.busy.setActive(false)
    }

    // MARK: routing

    var seedIndex: Int? {
        guard router.route.screen == .search, let p = router.route.param, p.hasPrefix("similar:") else { return nil }
        return Int(p.dropFirst(8))
    }

    private func routeChanged() {
        guard router.route.screen == .search else { return }
        applyRoute(router.route.param)
        render()
    }

    private func applyRoute(_ p: String?) {
        if let p, p.hasPrefix("q:") {
            let q = String(p.dropFirst(2))
            if router.searchQuery != q { router.searchQuery = q }
            setQuery(q, fromField: false)
        }
    }

    private func tokensChanged() {
        if router.searchSubmitToken != lastSubmitToken {
            lastSubmitToken = router.searchSubmitToken
            if router.route.screen == .search { submit() }
        }
        if router.focusSearchToken != lastFocusToken {
            lastFocusToken = router.focusSearchToken
            if router.route.screen == .search { root.field.focus() }   // ⌘F: this page's field (the top bar hides its own here)
        }
    }

    /// The router's query changed elsewhere (the top bar's search, an example, Back).
    private func externalQuery() {
        let q = router.searchQuery
        guard q != root.field.committed || q != root.field.text else { return }
        root.field.setText(q)
        if root.field.text == q { setQuery(q, fromField: false) }
    }

    // MARK: query

    /// Field keystroke: name search off the main thread now, the sound search after a pause.
    func fieldChanged(_ text: String) { setQuery(text, fromField: true) }
    /// Typing paused: the router gets the text (the top bar / other screens show the same query).
    func fieldCommitted(_ text: String) { if router.searchQuery != text { router.searchQuery = text } }

    private func setQuery(_ raw: String, fromField: Bool) {
        let q = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard q != query || namesFor != q else { return }
        query = q
        runNames()
        scheduleVibe(immediate: false)
        render()
    }

    private var wantNames: Bool { app.searchMode != .vibe }
    private var wantVibe: Bool { app.searchMode != .name }

    private func runNames() {
        nameGen &+= 1
        let gen = nameGen, q = query
        guard !q.isEmpty, wantNames else { names = ([], []); namesFor = q; return }
        let snap = library.snapshot
        // Off the main thread; the answer comes back as a run-loop source (common modes: also during tracking).
        DispatchQueue.global(qos: .userInitiated).async {
            let r: BrowseModel.NameHits = (snap.searchArtists(q, limit: 8), snap.songs(q, limit: 500))
            RunLoop.main.perform(inModes: [.common]) {
                MainActor.assumeIsolated { [weak self] in
                    guard let self, self.nameGen == gen else { return }   // a newer keystroke won
                    self.names = r
                    self.namesFor = q
                    self.render()
                }
            }
        }
    }

    private func optionsChanged() {
        let opts = "\(app.searchCount):\(app.searchMode.rawValue)"
        guard opts != vibeOpts else { return }
        let first = vibeOpts.isEmpty
        vibeOpts = opts
        if first { return }
        vibeFor = ""   // ⚙ options changed: search again
        runNames()
        scheduleVibe(immediate: false)
        render()
    }

    private func libraryChanged() {
        namesFor = "\u{0}"
        runNames()
        root.rebuildSongsTable(self)
        render()
    }

    private func playingChanged() {
        let id = app.player.currentID
        root.songs?.update { $0.playingID = id }
        root.vibeList.playingID = id
        root.simList.playingID = id
    }

    /// Return: record the query in history (Back returns to the previous one) and run the sound search now.
    func submit() {
        let q = query
        let param: String? = q.isEmpty ? nil : SearchRoute.query(q)
        if router.route.screen == .search, router.route.param != param {
            if router.route.param == nil || seedIndex != nil && param == nil { router.replaceParam(param) } else { router.go(.search, param) }
        }
        scheduleVibe(immediate: true)
    }

    func escape() {
        router.searchQuery = ""
        router.replaceParam(nil)
        setQuery("", fromField: false)
    }

    func example(_ ex: String) {
        root.field.setText(ex)
        router.searchQuery = ex
        setQuery(ex, fromField: false)
        router.searchSubmitToken += 1
    }

    /// The sound search. While typing it waits 350 ms for a pause; Return runs at once. Older answers are dropped.
    private func scheduleVibe(immediate: Bool) {
        vibeTask?.cancel()
        let q = query
        vibeTask = Task { @MainActor [weak self] in await self?.runVibe(q, immediate: immediate) }
    }

    private func runVibe(_ q: String, immediate: Bool) async {
        guard !q.isEmpty, wantVibe else {
            vibe = []; vibeBusy = false; vibeFor = ""; render(); return
        }
        if !immediate {
            try? await Task.sleep(for: .milliseconds(350))
            if Task.isCancelled { return }
        }
        if vibeFor == q && !vibeBusy { return }
        seq += 1
        let my = seq
        vibeBusy = true
        render()
        let have = Set(wantNames ? await BrowseModel.songs(q, library.snapshot) : [])
        let n = app.searchCount
        do {
            let r = try await app.api.search(q, n: n + min(have.count, 200), mode: .vibe)
            guard my == seq else { return }
            vibe = Array(r.filter { !have.contains($0.i) }.prefix(n))
            vibeFor = q
        } catch {
            guard my == seq else { return }
            if !((error as? SummitError) == .cancelled || error is CancellationError) {
                app.toasts.error(error, prefix: L("soundsLikeQ", ["x": q]))
            }
        }
        if my == seq { vibeBusy = false }
        render()
    }

    // MARK: similar

    private func similarInputsChanged() { if seedIndex != nil { render() } }

    private func loadSimilar(_ i: Int, space: String) {
        let key = "\(i):\(browse.similarN):\(space)"
        guard key != simKey else { return }
        simKey = key
        simTask?.cancel()
        simTask = Task { @MainActor [weak self] in await self?.runSimilar(i, space: space) }
    }

    private func runSimilar(_ i: Int, space: String) async {
        seq += 1
        let my = seq
        simBusy = true
        simWaiting = false
        render()
        // A new track has no sound fingerprint until background analysis reaches it: wait in place (retrying every
        // few seconds while this view is open) instead of an error toast. Other errors still toast.
        for _ in 0..<240 {
            do {
                let r = try await browse.neighbors(api: app.api, of: i, k: browse.similarN, space: space)
                guard my == seq else { return }
                sim = r
                simWaiting = false
                break
            } catch {
                guard my == seq else { return }
                guard "\(error) \(error.localizedDescription)".contains("no sound fingerprint yet") else {
                    app.toasts.error(error, prefix: L("ctx.similar"))
                    break
                }
                sim = []
                simWaiting = true
                simBusy = false
                render()
                try? await Task.sleep(for: .seconds(5))
                if Task.isCancelled || my != seq { return }
            }
        }
        if my == seq { simBusy = false }
        render()
    }

    // MARK: render (plain property sets; layout only when the arrangement changed)

    private func everything() -> [String] {
        let songs = wantNames && !query.isEmpty ? names.songs : []
        let have = Set(songs)
        return library.tracks(indices: songs + vibe.map(\.i).filter { !have.contains($0) }).map(\.id)
    }

    func render() {
        guard isViewLoaded else { return }
        let space = browse.space(library)
        if let i = seedIndex, let seed = library.track(at: i) {
            loadSimilar(i, space: space)
            root.showSimilar(seed: seed, sim: sim, busy: simBusy, waiting: simWaiting, space: space, vc: self)
            return
        }
        let shownNames: BrowseModel.NameHits = !query.isEmpty && wantNames && namesFor == query ? names
            : (!query.isEmpty && wantNames ? names : ([], []))   // the last answer stays up until the new one lands
        root.showQuery(query: query, names: shownNames, all: everything(), wantVibe: wantVibe,
                       vibe: vibe, vibeBusy: vibeBusy, vibeEmptyText: vibeFor == query ? Strings.searchVibeEmpty : "—",
                       space: space, vc: self)
    }

    // MARK: actions (from the views)

    var label: String { L("search", ["x": query]) }
    func playAll() { actions.play(everything(), label: label) }
    func saveAll() { let all = everything(), q = query; Task { await actions.saveAsPlaylist(all, suggested: q) } }
    func showOnMap() { router.go(.map, "search:" + query) }
    func play(_ t: Track, in list: [Track], label: String) { actions.play(t, in: list, label: label) }
    func toggleLike(_ id: String) { library.toggleLike(id) }
    func menu(_ ids: [String]) -> [TrackMenuItem] { actions.menu(ids) }
    func addToPlaylistItems(_ ids: [String]) -> [TrackMenuItem] { actions.addToPlaylistItems(ids) }
    func goToArtist(_ name: String) { actions.goToArtist(name) }
    func artistMenu(_ ids: [String]) -> [TrackMenuItem] {
        [.action(L("ctx.play"), symbol: "play.fill") { [weak self] in self?.actions.play(ids) },
         .submenu(L("ctx.addpl"), symbol: "text.badge.plus", addToPlaylistItems(ids))]
            + TagsUI.shared.menuItems(ids, surface: "search.artist")
    }
    func similarPlayAll(_ seed: Track) {
        actions.play([seed.id] + library.tracks(indices: sim).map(\.id), label: L("similarTo", ["x": seed.title]))
    }
    func similarSave(_ seed: Track) {
        let list = [seed.id] + library.tracks(indices: sim).map(\.id)
        Task { await actions.saveAsPlaylist(list, suggested: L("similarTo", ["x": seed.title])) }
    }
    func similarMap(_ seed: Track) { actions.showOnMap(seed.id) }
    func setSimilarN(_ n: Int) { browse.similarN = n }
}

// MARK: - views

@MainActor final class SearchRootView: LKView {
    let field = FlatSearchBox(prompt: L("searchPh"))
    private let header = LKView()
    private let headHair = LKHairline()
    private let playAll = LKButton(L("playAllShort"), icon: "play.fill", kind: .primary)
    private let save = LKButton(L("savePlaylist"), icon: "text.badge.plus", kind: .outline)
    private let map = LKButton(L("showOnMap"), icon: "circle.hexagongrid", kind: .ghost)

    // query mode
    private let empty = LKEmptyState()
    private let tryLabel = LKLabel()
    private var examples: [SearchExampleView] = []
    private let artists = SearchArtistStrip()
    private let artistsHair = LKHairline()
    private let songsHead = SearchColumnHead()
    private let songsHair = LKHairline(NSTokens.lineSoft)
    private let noNames = LKLabel()
    private(set) var songs: TrackTableController?
    private var songsTags: Bool?
    private var pendingTracks: [Track]?
    private let vibeHead = SearchColumnHead()
    private let vibeHair = LKHairline(NSTokens.lineSoft)
    let vibeList = SoundRowsTable()
    private let vibeEmpty = NSTextField(wrappingLabelWithString: "")
    let busy = IndeterminateLine()
    private let split = LKHairline()

    // similar mode
    private let simTitle = LKLabel()
    private let seedCard = SeedCardView()
    private let seedHair = LKHairline()
    private let simRowLabel = LKLabel()
    private let simN = LKSegmented<Int>()
    private let simHint = LKLabel()
    private let simRowHair = LKHairline(NSTokens.lineSoft)
    let simList = SoundRowsTable()
    private let simBusyLine = IndeterminateLine()
    private let simWaitHead = NSTextField(labelWithString: "")
    private let simWaitBody = NSTextField(wrappingLabelWithString: "")

    private enum Mode { case query, similar }
    private var mode = Mode.query
    private weak var vc: SearchViewController?
    // query arrangement
    private var hasQuery = false, hasArtists = false, showSongs = true, showVibe = true, hasActions = false
    private var songCount = 0

    func build(_ vc: SearchViewController) {
        self.vc = vc
        layer?.backgroundColor = NSTokens.bg.cgColor
        field.debounce = 0.15
        field.escapePassesThrough = false
        field.onTextChange = { [weak vc] in vc?.fieldChanged($0) }
        field.onCommit = { [weak vc] in vc?.fieldCommitted($0) }
        field.onSubmit = { [weak vc] _ in vc?.submit() }
        field.onEscape = { [weak vc] in vc?.escape() }
        field.toolTip = Strings.searchEnterHint + "  ↩"
        field.uiAnchor("search.field")
        playAll.action = { [weak vc] in vc?.playAll() }; playAll.tip(Strings.libPlayTip)
        save.action = { [weak vc] in vc?.saveAll() }; save.tip(Strings.libSaveTip)
        map.action = { [weak vc] in vc?.showOnMap() }; map.tip(Strings.searchShowOnMapTip)
        [field, playAll, save, map].forEach(header.addSubview)

        empty.set(L("nav.search"), symbol: "magnifyingglass", message: L("searchEmpty"), actionTitle: nil, action: nil)
        tryLabel.set(LKText.label(Strings.searchTry, 10, NSTokens.muted, tracking: 1.6))
        examples = Strings.searchExamples.map { ex in
            let v = SearchExampleView(ex)
            v.action = { [weak vc] in vc?.example(ex) }
            return v
        }
        artists.vc = vc
        artists.uiAnchor("search.artists")
        noNames.set(SText.body(L("noNameMatches"), 11, NSTokens.muted))
        noNames.alignment = .center
        vibeEmpty.alignment = .center
        vibeEmpty.isSelectable = false
        vibeList.vc = vc
        vibeList.uiAnchor("search.vibe")
        simList.vc = vc
        simList.showRegion = true
        simList.uiAnchor("search.similar")
        busy.toolTip = Strings.searchVibeBusy

        simTitle.set(LKText.label(L("ctx.similar"), 11, NSTokens.tube, tracking: 2))
        seedCard.vc = vc
        simRowLabel.set(LKText.label(L("soundsLike"), 10.5, NSTokens.sign, tracking: 2))
        simN.options = [10, 25, 50, 100, 250].map { ($0, "\($0)") }
        simN.onSelect = { [weak vc] in vc?.setSimilarN($0) }
        simN.toolTip = L("similarNTip")
        simHint.set(SText.body(Strings.searchSimilarHint, 11, NSTokens.faint))
        simWaitHead.attributedStringValue = SText.body(L("search.simWaitHead", en: "Summit is still listening to this track"), 14, NSTokens.text)
        simWaitHead.font = Typo.nsBody(14, weight: .semibold)
        simWaitHead.alignment = .center
        let p = NSMutableParagraphStyle(); p.alignment = .center
        simWaitBody.attributedStringValue = NSAttributedString(string: L("search.simWaitBody", en: "New tracks are analyzed in the background, usually within a few minutes. Its similar songs appear here by themselves."),
                                                               attributes: [.font: Typo.nsBody(11), .foregroundColor: NSTokens.muted, .paragraphStyle: p])
        simWaitBody.isSelectable = false
        simWaitHead.uiAnchor("search.simWaiting")

        for v: NSView in [header, headHair, empty, tryLabel, artists, artistsHair, songsHead, songsHair, noNames, vibeHead, vibeHair,
                          vibeList, vibeEmpty, split, busy, simTitle, seedCard, seedHair, simRowLabel, simN, simHint, simRowHair,
                          simList, simBusyLine, simWaitHead, simWaitBody] + examples {
            addSubview(v)
        }
        rebuildSongsTable(vc)
    }

    /// Columns depend on Tags (and so does the saved column layout): a new table when it flips.
    /// Made at the first layout with a real width: a table made at zero width squeezes its columns to their minimums and
    /// then grows them evenly (Title / Artist widths unlike the SwiftUI table's).
    func rebuildSongsTable(_ vc: SearchViewController) {
        let tags = BrowseModel.shared.showTags
        guard tags != songsTags else { return }
        guard bounds.width > 0 else { needsLayout = true; return }
        songsTags = tags
        let old = songs?.view
        let spec = TrackTableSpec(columns: tags ? [.liked, .title, .artist, .tags, .bpm, .time] : [.liked, .title, .artist, .bpm, .time],
                                  playingID: vc.app.player.currentID, autosaveName: tags ? "search.songs.tags" : "search.songs",
                                  onActivate: { [weak vc] t, list in vc?.play(t, in: list, label: vc?.label ?? "") },
                                  onToggleLike: { [weak vc] in vc?.toggleLike($0.id) },
                                  menu: { [weak vc] ids in vc?.menu(ids) ?? [] })
        let c = TrackTableController(spec)
        c.view.frame = NSRect(x: 0, y: 0, width: bounds.width, height: max(200, bounds.height - 200))
        if let old { c.update { $0.tracks = [] }; old.removeFromSuperview() }
        songs = c
        addSubview(c.view, positioned: .above, relativeTo: songsHair)
        c.view.uiAnchor("search.songs")
        needsLayout = true
    }

    func showQuery(query: String, names: BrowseModel.NameHits, all: [String], wantVibe: Bool, vibe: [SearchHit], vibeBusy: Bool,
                   vibeEmptyText: String, space: String, vc: SearchViewController) {
        mode = .query
        let lib = vc.app.library
        hasQuery = !query.isEmpty
        hasActions = !all.isEmpty
        hasArtists = hasQuery && !names.artists.isEmpty
        showSongs = hasQuery && (!names.songs.isEmpty || !wantVibe) || hasQuery && wantVibe == false
        showVibe = hasQuery && wantVibe
        if hasQuery && names.songs.isEmpty && wantVibe { showSongs = false }
        if hasArtists { artists.set(names.artists, library: lib) }
        let tracks = showSongs ? lib.tracks(indices: names.songs) : []
        songCount = tracks.count
        songsHead.set(L("songs"), count: tracks.count)
        pendingTracks = tracks
        songs?.update { $0.tracks = tracks }
        vibeHead.set(L("soundsLikeQ", ["x": query]), count: vibeBusy ? nil : vibe.count)
        let scores = Dictionary(vibe.map { ($0.i, $0.score) }, uniquingKeysWith: { a, _ in a })
        vibeList.set(indices: vibe.map(\.i), scores: scores, space: space, label: L("search", ["x": query]), library: lib)
        vibeList.alphaValue = vibeBusy ? 0.45 : 1
        let p = NSMutableParagraphStyle(); p.alignment = .center
        vibeEmpty.attributedStringValue = NSAttributedString(string: vibeEmptyText, attributes: [.font: Typo.nsBody(11), .foregroundColor: NSTokens.muted, .paragraphStyle: p])
        vibeEmpty.isHidden = !(vibe.isEmpty && !vibeBusy)
        vibeList.isHidden = !vibeEmpty.isHidden
        busy.isHidden = !vibeBusy
        applyVisibility()
        needsLayout = true
    }

    func showSimilar(seed: Track, sim: [Int], busy b: Bool, waiting: Bool, space: String, vc: SearchViewController) {
        mode = .similar
        let lib = vc.app.library
        let regions = BrowseModel.shared.regions(lib, space: space)
        let c = lib.spaces[space].flatMap { $0.c.indices.contains(seed.index) ? $0.c[seed.index] : nil }
        let color = c.map { NSColor(Tokens.paletteColor(regions.slot(cluster: $0))) } ?? NSTokens.faint
        seedCard.set(seed, color: color, art: vc.app.art)
        simN.selection = BrowseModel.shared.similarN
        simList.set(indices: sim, scores: [:], space: space, label: L("similarTo", ["x": seed.title]), library: lib)
        simList.alphaValue = b ? 0.45 : 1
        simBusyLine.isHidden = !(b || waiting)
        simWaitHead.isHidden = !waiting
        simWaitBody.isHidden = !waiting
        playAll.action = { [weak vc] in vc?.similarPlayAll(seed) }
        save.action = { [weak vc] in vc?.similarSave(seed) }
        map.action = { [weak vc] in vc?.similarMap(seed) }
        hasActions = true
        applyVisibility()
        needsLayout = true
    }

    private func applyVisibility() {
        let q = mode == .query, s = !q
        field.isHidden = !q
        if q, let vc {
            playAll.action = { [weak vc] in vc?.playAll() }
            save.action = { [weak vc] in vc?.saveAll() }
            map.action = { [weak vc] in vc?.showOnMap() }
        }
        for b in [playAll, save, map] { b.isHidden = !hasActions }
        empty.isHidden = !(q && !hasQuery)
        tryLabel.isHidden = empty.isHidden
        examples.forEach { $0.isHidden = empty.isHidden }
        artists.isHidden = !(q && hasArtists); artistsHair.isHidden = artists.isHidden
        let songsOn = q && showSongs
        songsHead.isHidden = !songsOn; songsHair.isHidden = !songsOn
        songs?.view.isHidden = !(songsOn && songCount > 0)
        noNames.isHidden = !(songsOn && songCount == 0)
        let vibeOn = q && showVibe
        vibeHead.isHidden = !vibeOn; vibeHair.isHidden = !vibeOn
        if !vibeOn { vibeList.isHidden = true; vibeEmpty.isHidden = true; busy.isHidden = true }
        split.isHidden = !(songsOn && vibeOn)
        for v: NSView in [simTitle, seedCard, seedHair, simRowLabel, simN, simHint, simRowHair, simList] { v.isHidden = !s }
        if !s { simBusyLine.isHidden = true; simWaitHead.isHidden = true; simWaitBody.isHidden = true }
        simTitle.isHidden = !s
    }

    override func layout() {
        super.layout()
        let w = bounds.width, h = bounds.height
        if let vc, songsTags != BrowseModel.shared.showTags { rebuildSongsTable(vc); if let t = pendingTracks { songs?.update { $0.tracks = t } }; applyVisibility() }
        let px = 1 / max(1, window?.backingScaleFactor ?? 2)
        header.frame = NSRect(x: 0, y: 0, width: w, height: 52)
        headHair.frame = NSRect(x: 0, y: 52, width: w, height: px)
        // header: field (≤ 560) left, actions right
        var x = w - Tokens.s4
        for b in [map, save, playAll] where !b.isHidden {
            let bw = b.width
            x -= bw
            b.frame = NSRect(x: x, y: 12, width: bw, height: 28)
            x -= Tokens.s3
        }
        let fieldMax = (hasActions ? x - Tokens.s2 + Tokens.s3 : w - Tokens.s4) - Tokens.s4
        field.frame = NSRect(x: Tokens.s4, y: 12, width: max(120, min(560, fieldMax)), height: 28)
        simTitle.place(in: NSRect(x: Tokens.s4, y: 0, width: 300, height: 52), font: RailText.label(11))
        let top: CGFloat = 52 + px

        if mode == .similar { layoutSimilar(top: top, w: w, h: h, px: px); return }

        if !empty.isHidden {
            empty.frame = NSRect(x: 0, y: top, width: w, height: 260)
            // Try: example example …
            let tw = LKText.width(Strings.searchTry, 10, tracking: 1.6)
            let ews = examples.map(\.width)
            let total = tw + Tokens.s1 + Tokens.s1 + ews.reduce(0, +) + CGFloat(max(0, ews.count - 1)) * Tokens.s1
            var ex = ((w - total) / 2).rounded()
            let ey = empty.frame.maxY + Tokens.s4
            tryLabel.place(in: NSRect(x: ex, y: ey, width: tw + 2, height: 22), font: RailText.label(10))
            ex += tw + Tokens.s1 + Tokens.s1
            for (k, e) in examples.enumerated() { e.frame = NSRect(x: ex, y: ey, width: ews[k], height: 22); ex += ews[k] + Tokens.s1 }
            return
        }
        var y = top
        if !artists.isHidden {
            artists.frame = NSRect(x: 0, y: y, width: w, height: 64)
            y += 64
            artistsHair.frame = NSRect(x: 0, y: y, width: w, height: px)
            y += px
        }
        let area = NSRect(x: 0, y: y, width: w, height: max(0, h - y))
        let both = !songsHead.isHidden && !vibeHead.isHidden
        let wide = w >= 1000
        var songsR = area, vibeR = area
        if both {
            if wide {
                let half = (area.width - px) / 2
                songsR = NSRect(x: 0, y: y, width: half, height: area.height)
                split.frame = NSRect(x: half, y: y, width: px, height: area.height)
                vibeR = NSRect(x: half + px, y: y, width: area.width - half - px, height: area.height)
            } else {
                let half = (area.height - px) / 2
                songsR = NSRect(x: 0, y: y, width: w, height: half)
                split.frame = NSRect(x: 0, y: y + half, width: w, height: px)
                vibeR = NSRect(x: 0, y: y + half + px, width: w, height: area.height - half - px)
            }
        }
        if !songsHead.isHidden { layoutColumn(songsR, head: songsHead, hair: songsHair, px: px) { r in
            self.songs?.view.frame = r
            self.noNames.place(in: r, font: Typo.nsBody(11))
        } }
        if !vibeHead.isHidden { layoutColumn(vibeR, head: vibeHead, hair: vibeHair, px: px) { r in
            self.vibeList.frame = r
            self.vibeEmpty.frame = r.insetBy(dx: Tokens.s6, dy: Tokens.s6)
            let eh = ceil(self.vibeEmpty.attributedStringValue.boundingRect(with: NSSize(width: r.width - 2 * Tokens.s6, height: 400), options: [.usesLineFragmentOrigin]).height) + 2
            self.vibeEmpty.frame = NSRect(x: r.minX + Tokens.s6, y: (r.midY - eh / 2).rounded(), width: r.width - 2 * Tokens.s6, height: eh)
            self.busy.frame = NSRect(x: r.minX, y: r.minY, width: r.width, height: 2)
        } }
    }

    private func layoutColumn(_ r: NSRect, head: SearchColumnHead, hair: LKHairline, px: CGFloat, body: (NSRect) -> Void) {
        head.frame = NSRect(x: r.minX, y: r.minY, width: r.width, height: 32)
        hair.frame = NSRect(x: r.minX, y: r.minY + 32, width: r.width, height: px)
        body(NSRect(x: r.minX, y: r.minY + 32 + px, width: r.width, height: max(0, r.height - 32 - px)))
    }

    private func layoutSimilar(top: CGFloat, w: CGFloat, h: CGFloat, px: CGFloat) {
        var y = top
        seedCard.frame = NSRect(x: 0, y: y, width: w, height: 96); y += 96
        seedHair.frame = NSRect(x: 0, y: y, width: w, height: px); y += px
        let lw = LKText.width(L("soundsLike"), 10.5, tracking: 2)
        simRowLabel.place(in: NSRect(x: Tokens.s4, y: y, width: lw + 2, height: 36), font: RailText.label(10.5))
        simN.frame = NSRect(x: Tokens.s4 + lw + Tokens.s3, y: y + 7, width: simN.width, height: simN.height)
        let hx = simN.frame.maxX + Tokens.s3
        let hintW = min(RailText.width(Strings.searchSimilarHint, Typo.nsBody(11)) + 4, max(0, w - Tokens.s4 - hx))
        simHint.place(in: NSRect(x: w - Tokens.s4 - hintW, y: y, width: hintW, height: 36), font: Typo.nsBody(11))
        y += 36
        simRowHair.frame = NSRect(x: 0, y: y, width: w, height: px); y += px
        let r = NSRect(x: 0, y: y, width: w, height: max(0, h - y))
        simList.frame = r
        simBusyLine.frame = NSRect(x: 0, y: y, width: w, height: 2)
        let hy = y + Tokens.s6 * 2
        simWaitHead.frame = NSRect(x: 0, y: hy, width: w, height: 20)
        simWaitBody.frame = NSRect(x: ((w - 420) / 2).rounded(), y: hy + 20 + Tokens.s2, width: 420, height: 34)
    }
}

/// A column title ("SONGS 123").
@MainActor final class SearchColumnHead: LKView {
    private let title = LKLabel()
    private let count = LKLabel()
    private var titleW: CGFloat = 0
    func set(_ t: String, count n: Int?) {
        title.set(LKText.label(t, 10.5, NSTokens.sign, tracking: 2))
        titleW = LKText.width(t, 10.5, tracking: 2)
        count.set(LKText.mono(n?.formatted() ?? "", 10.5, NSTokens.faint))
        if title.superview == nil { addSubview(title); addSubview(count) }
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let cw = count.attributedStringValue.length == 0 ? 0 : count.attributedStringValue.size().width.rounded(.up) + 2
        let tw = max(0, min(titleW + 2, bounds.width - 2 * Tokens.s4 - (cw > 0 ? cw + Tokens.s2 : 0)))   // the title truncates, the count stays
        title.place(in: NSRect(x: Tokens.s4, y: -1.5, width: tw, height: bounds.height), font: RailText.label(10.5))
        count.place(in: NSRect(x: Tokens.s4 + tw + Tokens.s2, y: -2, width: cw, height: bounds.height), font: LKText.tabular(10.5))
    }
}

/// An example query under the empty Search: plain text that lights up on hover (no box).
@MainActor final class SearchExampleView: LKControl {
    private let text: String
    init(_ text: String) {
        self.text = text
        super.init(frame: .zero)
        title = text
        tip(L("searchPh"))
    }
    required init?(coder: NSCoder) { fatalError() }
    var width: CGFloat { (RailText.width(text, Typo.nsBody(12)) + 12).rounded(.up) }
    override func draw(_ dirtyRect: NSRect) {
        var attrs: [NSAttributedString.Key: Any] = [.font: Typo.nsBody(12), .foregroundColor: hover ? NSTokens.hi : NSTokens.tube]
        if hover { attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue; attrs[.underlineColor] = NSTokens.tube.withAlphaComponent(0.6) }
        let a = NSAttributedString(string: text, attributes: attrs)
        let s = a.size()
        a.draw(at: NSPoint(x: 6, y: ((bounds.height - s.height) / 2).rounded()))
    }
}

/// A thin indeterminate progress line (sign-blue sweep): a Core Animation sweep (the render server moves it, not the
/// main thread), stopped while the screen is hidden.
@MainActor final class IndeterminateLine: NSView {
    private let bar = CALayer()
    private var on = true
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.masksToBounds = true
        bar.backgroundColor = NSTokens.sign.cgColor
        bar.shadowColor = NSTokens.sign.cgColor
        bar.shadowRadius = 3
        bar.shadowOpacity = 1
        bar.shadowOffset = .zero
        layer?.addSublayer(bar)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override var isHidden: Bool { didSet { if isHidden != oldValue { restart() } } }
    func setActive(_ a: Bool) { on = a; restart() }
    override func layout() { super.layout(); restart() }
    private func restart() {
        bar.removeAllAnimations()
        let w = bounds.width
        CATransaction.begin(); CATransaction.setDisableActions(true)
        bar.frame = CGRect(x: -0.3 * w, y: 0, width: w * 0.3, height: 2)
        CATransaction.commit()
        guard on, !isHidden, w > 0 else { return }
        let a = CABasicAnimation(keyPath: "position.x")
        a.fromValue = -0.3 * w + w * 0.15
        a.toValue = w + w * 0.15
        a.duration = 1.1
        a.repeatCount = .infinity
        bar.add(a, forKey: "sweep")
    }
}

/// Artists found by name: a horizontal strip of tiles (cover, name, track count). Click opens the artist in the
/// Library; drag adds all their songs; right-click: play, add to playlist, tags.
@MainActor final class SearchArtistStrip: NSScrollView {
    weak var vc: SearchViewController?
    private let doc = LKView()
    private let label = LKLabel()
    private var tiles: [ArtistTileView] = []
    private var key: [String] = []

    override init(frame: NSRect) {
        super.init(frame: frame)
        drawsBackground = false
        hasHorizontalScroller = false
        hasVerticalScroller = false
        horizontalScrollElasticity = .allowed
        verticalScrollElasticity = .none
        documentView = doc
        label.set(LKText.label(L("artists"), 10, NSTokens.sign, tracking: 2))
        doc.addSubview(label)
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(_ artists: [LibraryStore.Artist], library: LibraryStore) {
        let k = artists.map { "\($0.name)\u{1}\($0.tracks.count)" }
        guard k != key else { return }
        key = k
        tiles.forEach { $0.removeFromSuperview() }
        tiles = artists.map { a in
            let t = ArtistTileView()
            t.set(a, ids: library.tracks(indices: a.tracks).map(\.id), art: vc?.app.art)
            t.action = { [weak self] in self?.vc?.goToArtist(a.name) }
            t.menuItems = { [weak self, ids = t.ids] in self?.vc?.artistMenu(ids) ?? [] }
            doc.addSubview(t)
            return t
        }
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let lw = LKText.width(L("artists"), 10, tracking: 2)
        var x = Tokens.s4
        label.place(in: NSRect(x: x, y: 0, width: lw + 2, height: 64), font: RailText.label(10))
        x += lw + Tokens.s4
        for t in tiles {
            let tw = t.width
            t.frame = NSRect(x: x, y: 12, width: tw, height: 40)
            x += tw + Tokens.s4
        }
        doc.frame = NSRect(x: 0, y: 0, width: max(bounds.width, x), height: 64)
    }
}

@MainActor final class ArtistTileView: LKControl, NSDraggingSource {
    private let art = CALayer()
    private let note = CALayer()   // no cover: a music note, as Art draws
    private var name = ""
    private var count = ""
    private(set) var ids: [String] = []
    var menuItems: () -> [TrackMenuItem] = { [] }
    private var nameW: CGFloat = 0
    private var artTask: Task<Void, Never>?

    override init(frame: NSRect) {
        super.init(frame: frame)
        art.backgroundColor = NSTokens.raised.cgColor
        art.cornerRadius = 2
        art.masksToBounds = true
        art.contentsGravity = .resizeAspectFill
        layer?.addSublayer(art)
        tip(Strings.searchArtistTip)
        if let img = LKText.symbol("music.note", 13, .light) { note.contents = tinted(img, NSTokens.faint); note.contentsGravity = .center; note.contentsScale = 2 }
        art.addSublayer(note)
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(_ a: LibraryStore.Artist, ids: [String], art cache: ArtCache?) {
        name = a.name
        count = L("nTracks", ["n": a.tracks.count.formatted()])
        self.ids = ids
        title = a.name
        nameW = min(160, max(RailText.width(name, Typo.nsBody(12.5, weight: .semibold)), RailText.width(count, Typo.nsBody(11))))
        artTask?.cancel()
        art.contents = nil
        if let first = ids.first, let cache {
            let scale = NSScreen.main?.backingScaleFactor ?? 2
            let px = Int(40 * scale)
            if let img = cache.cached(first, pixels: px) { art.contents = img } else {
                artTask = Task { @MainActor [weak self] in
                    let img = await cache.image(first, pixels: px)
                    guard let self, !Task.isCancelled else { return }
                    CATransaction.begin(); CATransaction.setDisableActions(true)
                    self.art.contents = img
                    self.note.isHidden = img != nil
                    CATransaction.commit()
                }
            }
        }
        note.isHidden = art.contents != nil
        needsDisplay = true
    }
    var width: CGFloat { 40 + Tokens.s2 + nameW.rounded(.up) }

    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        art.frame = CGRect(x: 0, y: 0, width: 40, height: 40)
        note.frame = CGRect(x: 0, y: 0, width: 40, height: 40)
        note.isHidden = art.contents != nil
        CATransaction.commit()
    }
    override func draw(_ dirtyRect: NSRect) {
        let n = NSAttributedString(string: name, attributes: [.font: Typo.nsBody(12.5, weight: .semibold), .foregroundColor: hover ? NSTokens.hi : NSTokens.text])
        let c = NSAttributedString(string: count, attributes: [.font: Typo.nsBody(11), .foregroundColor: NSTokens.muted])
        let x: CGFloat = 40 + Tokens.s2
        let tw = bounds.width - x
        let nh = n.size().height, ch = c.size().height
        let y0 = ((bounds.height - nh - 2 - ch) / 2).rounded()
        n.draw(with: NSRect(x: x, y: y0, width: tw, height: nh), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
        c.draw(with: NSRect(x: x, y: y0 + nh + 2, width: tw, height: ch), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
    }

    private var downAt: NSPoint?
    override func mouseDown(with e: NSEvent) { downAt = e.locationInWindow; super.mouseDown(with: e) }
    override func mouseDragged(with e: NSEvent) {
        guard let d = downAt, hypot(e.locationInWindow.x - d.x, e.locationInWindow.y - d.y) > 4, !ids.isEmpty else { return }
        downAt = nil
        let item = NSDraggingItem(pasteboardWriter: TrackDrag.pasteboardItem(ids: ids, titles: name))
        item.setDraggingFrame(bounds, contents: nil)
        beginDraggingSession(with: [item], event: e, source: self)
        mouseExited(with: e)
    }
    func draggingSession(_ s: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation { .copy }
    override func menu(for event: NSEvent) -> NSMenu? { SummitMenu.make(menuItems()) }
}

/// The seed of "Similar songs": cover with its region colour, title, artist · BPM · key, heart. Double-click plays the
/// list; right-click: the track menu; drag: the track.
@MainActor final class SeedCardView: LKView, NSDraggingSource {
    weak var vc: SearchViewController?
    private let art = CALayer()
    private let colorBar = CALayer()
    private let note = CALayer()   // no cover: a music note, as Art draws
    private let head = LKLabel()
    private let titleL = LKLabel()
    private let sub = LKLabel()
    private let heart = SymbolButton()
    private var seed: Track?
    private var artTask: Task<Void, Never>?

    override init(frame: NSRect) {
        super.init(frame: frame)
        art.backgroundColor = NSTokens.raised.cgColor
        art.masksToBounds = true
        art.contentsGravity = .resizeAspectFill
        layer?.addSublayer(art)
        layer?.addSublayer(colorBar)
        if let img = LKText.symbol("music.note", 20, .light) {
            note.contents = tinted(img, NSTokens.faint)
            note.contentsGravity = .center
            note.contentsScale = 2
        }
        art.addSublayer(note)
        head.set(LKText.label(L("similarHead"), 9.5, NSTokens.sign, tracking: 2))
        [head, titleL, sub, heart].forEach(addSubview)
        toolTip = Strings.searchSimilarSeedTip
        heart.action = { [weak self] in if let s = self?.seed { self?.vc?.toggleLike(s.id) } }
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(_ t: Track, color: NSColor, art cache: ArtCache) {
        let changed = seed?.id != t.id
        seed = t
        titleL.set(NSAttributedString(string: t.title, attributes: [.font: Typo.nsBody(16, weight: .semibold), .foregroundColor: NSTokens.hi]))
        sub.set(SText.body("\(t.artist) · \(t.bpm.map { "\($0) BPM" } ?? "— BPM") · \(t.key ?? "—")", 11, NSTokens.muted))
        heart.set(t.liked ? "heart.fill" : "heart", size: 14, color: t.liked ? NSTokens.sign : NSTokens.muted)
        heart.tip(t.liked ? Strings.libUnlike : L("like"))
        CATransaction.begin(); CATransaction.setDisableActions(true)
        colorBar.backgroundColor = color.cgColor
        CATransaction.commit()
        if changed {
            artTask?.cancel()
            art.contents = nil
            let px = Int(64 * (NSScreen.main?.backingScaleFactor ?? 2))
            if let img = cache.cached(t.id, pixels: px) { art.contents = img } else {
                let id = t.id
                artTask = Task { @MainActor [weak self] in
                    let img = await cache.image(id, pixels: px)
                    guard let self, !Task.isCancelled else { return }
                    CATransaction.begin(); CATransaction.setDisableActions(true); self.art.contents = img; self.note.isHidden = img != nil; CATransaction.commit()
                }
            }
        }
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let y0 = Tokens.s4
        CATransaction.begin(); CATransaction.setDisableActions(true)
        art.frame = CGRect(x: Tokens.s6, y: y0, width: 64, height: 64)
        note.frame = CGRect(x: 0, y: 0, width: 64, height: 64)
        note.isHidden = art.contents != nil
        colorBar.frame = CGRect(x: Tokens.s6, y: y0 + 61, width: 64, height: 3)
        CATransaction.commit()
        let x = Tokens.s6 + 64 + Tokens.s4
        let tw = seed.map { RailText.width($0.title, Typo.nsBody(16, weight: .semibold)) } ?? 0
        let maxW = max(0, bounds.width - x - 60)
        let lineW = min(maxW, 600)
        head.place(in: NSRect(x: x, y: y0 + 8, width: lineW, height: 12), font: RailText.label(9.5))
        let titleW = min(tw + 2, maxW)
        titleL.place(in: NSRect(x: x, y: y0 + 19, width: titleW, height: 22), font: Typo.nsBody(16, weight: .semibold))
        sub.place(in: NSRect(x: x, y: y0 + 40, width: lineW, height: 16), font: Typo.nsBody(11))
        let subW = seed.map { RailText.width("\($0.artist) · \($0.bpm.map { "\($0) BPM" } ?? "— BPM") · \($0.key ?? "—")", Typo.nsBody(11)) } ?? 0
        heart.frame = NSRect(x: x + max(titleW, min(subW, lineW)) + Tokens.s4, y: y0 + 19, width: 22, height: 22)
    }

    override func mouseDown(with e: NSEvent) {
        if e.clickCount == 2, let s = seed { vc?.similarPlayAll(s) }
        downAt = e.locationInWindow
    }
    private var downAt: NSPoint?
    override func mouseDragged(with e: NSEvent) {
        guard let d = downAt, let s = seed, hypot(e.locationInWindow.x - d.x, e.locationInWindow.y - d.y) > 4 else { return }
        downAt = nil
        let item = NSDraggingItem(pasteboardWriter: TrackDrag.pasteboardItem(ids: [s.id], titles: "\(s.artist) – \(s.title)"))
        item.setDraggingFrame(art.frame, contents: nil)
        beginDraggingSession(with: [item], event: e, source: self)
    }
    func draggingSession(_ s: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation { .copy }
    override func menu(for event: NSEvent) -> NSMenu? { seed.map { SummitMenu.make(vc?.menu([$0.id]) ?? []) } }
}

// MARK: - the compact rows list ("Sounds like", "Similar songs")

/// AppKit version of TrackRowList: region dot, title · artist, optional region name and match bar, BPM, heart, ＋ on
/// hover / selection. Native NSTableView selection (click, ⌘, ⇧, arrows), double-click / Return plays the list from that
/// row, drag adds the selection, right-click opens the track menu (built at open). Rows draw themselves (one view each).
@MainActor final class SoundRowsTable: NSScrollView, NSTableViewDataSource, NSTableViewDelegate {
    weak var vc: SearchViewController?
    var showRegion = false
    private let table = SoundRowsTableView()
    private(set) var tracks: [Track] = []
    private var scores: [Int: Double] = [:]
    private var dots: [NSColor] = []
    private var regionNames: [String?] = []
    private var label = ""
    private var key = ""
    var playingID: String? {
        didSet {
            guard playingID != oldValue else { return }
            let rows = IndexSet(tracks.indices.filter { tracks[$0].id == playingID || tracks[$0].id == oldValue })
            for r in rows { (table.rowView(atRow: r, makeIfNecessary: false) as? SoundRowView)?.needsDisplay = true }
        }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        let col = NSTableColumn(identifier: .init("row"))
        col.resizingMask = .autoresizingMask
        table.addTableColumn(col)
        table.headerView = nil
        table.style = .plain
        table.rowHeight = Tokens.rowHeight + 2
        table.intercellSpacing = .zero
        table.backgroundColor = NSTokens.bg
        table.selectionHighlightStyle = .none
        table.allowsMultipleSelection = true
        table.allowsEmptySelection = true
        table.focusRingType = .none
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.doubleAction = #selector(activate)
        table.owner = self
        table.setDraggingSourceOperationMask(.copy, forLocal: true)
        table.setDraggingSourceOperationMask(.copy, forLocal: false)
        table.toolTip = Strings.libRowHint
        table.menu = SummitMenu.lazy { [weak self] in self?.menuItems() ?? [] }
        table.appearance = NSAppearance(named: .darkAqua)
        documentView = table
        hasVerticalScroller = true
        autohidesScrollers = true
        scrollerStyle = .overlay
        drawsBackground = true
        backgroundColor = NSTokens.bg
        appearance = NSAppearance(named: .darkAqua)
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(indices: [Int], scores: [Int: Double], space: String, label: String, library: LibraryStore) {
        let k = "\(library.revision)|\(space)|\(showRegion)|\(indices.count)|\(indices.prefix(400).map(String.init).joined(separator: ","))|\(scores.count)"
        self.label = label
        guard k != key else { return }
        key = k
        let regions = BrowseModel.shared.regions(library, space: space)
        let sp = library.spaces[space]
        tracks = library.tracks(indices: indices)
        self.scores = scores
        dots = tracks.map { t in
            let c = sp.flatMap { $0.c.indices.contains(t.index) ? $0.c[t.index] : nil }
            return c.map { NSColor(Tokens.paletteColor(regions.slot(cluster: $0))) } ?? NSTokens.faint
        }
        regionNames = tracks.map { t in
            guard showRegion else { return nil }
            let c = sp.flatMap { $0.c.indices.contains(t.index) ? $0.c[t.index] : nil }
            return c.map { regions.name(cluster: $0) }
        }
        let keep = Set(selectedIDs)
        table.reloadData()
        let rows = IndexSet(tracks.indices.filter { keep.contains(tracks[$0].id) })
        table.selectRowIndexes(rows, byExtendingSelection: false)
    }

    var selectedIDs: [String] { table.selectedRowIndexes.compactMap { tracks.indices.contains($0) ? tracks[$0].id : nil } }

    /// The ids an action on `row` applies to: the selection if the row is in it, else the row.
    func ids(for row: Int) -> [String] {
        guard tracks.indices.contains(row) else { return [] }
        return table.selectedRowIndexes.contains(row) ? selectedIDs : [tracks[row].id]
    }

    private func menuItems() -> [TrackMenuItem] {
        let r = table.clickedRow
        let ids = r >= 0 ? ids(for: r) : selectedIDs
        guard !ids.isEmpty, let vc else { return [] }
        return vc.menu(ids)
    }

    @objc func activate() {
        let r = table.clickedRow >= 0 ? table.clickedRow : table.selectedRow
        guard tracks.indices.contains(r) else { return }
        vc?.play(tracks[r], in: tracks, label: label)
    }
    func toggleLike(_ row: Int) { if tracks.indices.contains(row) { vc?.toggleLike(tracks[row].id) } }
    func addToPlaylist(_ row: Int, from v: NSView, at p: NSPoint) {
        guard let vc else { return }
        SummitMenu.popUp(vc.addToPlaylistItems(ids(for: row)), in: v, at: p)
    }

    func numberOfRows(in tableView: NSTableView) -> Int { tracks.count }
    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? { nil }
    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        let v = (tableView.makeView(withIdentifier: SoundRowView.id, owner: nil) as? SoundRowView) ?? SoundRowView()
        v.identifier = SoundRowView.id
        v.owner = self
        v.row = row
        v.needsDisplay = true
        return v
    }
    func tableViewSelectionDidChange(_ n: Notification) {
        table.enumerateAvailableRowViews { v, _ in v.needsDisplay = true }
    }
    func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
        let sel = tableView.selectedRowIndexes.contains(row) ? Array(tableView.selectedRowIndexes) : [row]
        guard row == sel.first else { return nil }
        let ts = sel.compactMap { tracks.indices.contains($0) ? tracks[$0] : nil }
        return TrackDrag.pasteboardItem(ids: ts.map(\.id), titles: ts.map { "\($0.artist) – \($0.title)" }.joined(separator: "\n"))
    }

    // row data for drawing
    func track(_ r: Int) -> Track? { tracks.indices.contains(r) ? tracks[r] : nil }
    func dot(_ r: Int) -> NSColor { dots.indices.contains(r) ? dots[r] : NSTokens.faint }
    func region(_ r: Int) -> String? { regionNames.indices.contains(r) ? regionNames[r] : nil }
    func score(_ r: Int) -> Double? { tracks.indices.contains(r) ? scores[tracks[r].index] : nil }
    func isSelected(_ r: Int) -> Bool { table.selectedRowIndexes.contains(r) }
}

@MainActor final class SoundRowsTableView: NSTableView {
    weak var owner: SoundRowsTable?
    override func keyDown(with e: NSEvent) {
        if e.keyCode == 36 || e.keyCode == 76 { owner?.activate(); return }   // Return plays from the selected row
        super.keyDown(with: e)
    }
}

@MainActor final class SoundRowView: NSTableRowView {
    static let id = NSUserInterfaceItemIdentifier("soundRow")
    weak var owner: SoundRowsTable?
    var row = 0
    private var hover = false
    private var area: NSTrackingArea?

    override var isFlipped: Bool { true }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let area { removeTrackingArea(area) }
        let a = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self)
        addTrackingArea(a); area = a
    }
    override func mouseEntered(with e: NSEvent) { hover = true; needsDisplay = true }
    override func mouseExited(with e: NSEvent) { hover = false; needsDisplay = true }
    override func prepareForReuse() { super.prepareForReuse(); hover = false }

    private var plusRect: NSRect { NSRect(x: bounds.width - Tokens.s3 - 20, y: 0, width: 20, height: bounds.height) }
    private var heartRect: NSRect { NSRect(x: plusRect.minX - Tokens.s2 - 20, y: 0, width: 20, height: bounds.height) }

    override func mouseDown(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        if e.clickCount == 1, heartRect.contains(p) { owner?.toggleLike(row); return }
        if e.clickCount == 1, plusRect.contains(p), hover || owner?.isSelected(row) == true {
            owner?.addToPlaylist(row, from: self, at: NSPoint(x: plusRect.minX, y: bounds.maxY)); return
        }
        super.mouseDown(with: e)
    }

    override func drawBackground(in dirtyRect: NSRect) {}
    override func drawSelection(in dirtyRect: NSRect) {}
    override func draw(_ dirtyRect: NSRect) {
        guard let o = owner, let t = o.track(row) else { return }
        let sel = o.isSelected(row), playing = t.id == o.playingID
        let bg: NSColor? = sel ? NSTokens.selection : playing ? NSTokens.sign.withAlphaComponent(0.1) : hover ? NSTokens.hover : nil
        if let bg { bg.setFill(); bounds.fill() }
        if sel || playing { NSTokens.sign.setFill(); NSRect(x: 0, y: 0, width: 2, height: bounds.height).fill() }
        NSTokens.lineSoft.setFill(); NSRect(x: 0, y: bounds.height - 1, width: bounds.width, height: 1).fill()
        let midY = bounds.height / 2
        var x = Tokens.s3
        // dot (with glow)
        let dot = o.dot(row)
        NSGraphicsContext.saveGraphicsState()
        let sh = NSShadow(); sh.shadowColor = dot.withAlphaComponent(0.7); sh.shadowBlurRadius = 3; sh.set()
        dot.setFill(); NSBezierPath(ovalIn: NSRect(x: x, y: midY - 3.5, width: 7, height: 7)).fill()
        NSGraphicsContext.restoreGraphicsState()
        x += 7 + Tokens.s2
        if playing, let img = LKText.symbol("speaker.wave.2.fill", 9, .regular) {
            let s = img.size
            tinted(img, NSTokens.sign).draw(in: NSRect(x: x, y: midY - s.height / 2, width: s.width, height: s.height))
            x += s.width + Tokens.s2
        }
        // right side, from the right edge
        var r = heartRect.minX
        let heartImg = LKText.symbol(t.liked ? "heart.fill" : "heart", 10.5, .semibold)
        if let img = heartImg {
            let s = img.size
            let c = t.liked ? NSTokens.sign : NSTokens.faint.withAlphaComponent(hover ? 1 : 0.5)
            tinted(img, c).draw(in: NSRect(x: heartRect.midX - s.width / 2, y: midY - s.height / 2, width: s.width, height: s.height))
        }
        if hover || sel, let img = LKText.symbol("plus", 11, .semibold) {
            let s = img.size
            tinted(img, NSTokens.muted).draw(in: NSRect(x: plusRect.midX - s.width / 2, y: midY - s.height / 2, width: s.width, height: s.height))
        }
        r -= Tokens.s2
        let bpm = NSAttributedString(string: t.bpm.map(String.init) ?? "", attributes: [.font: LKText.tabular(11), .foregroundColor: NSTokens.muted])
        let bs = bpm.size()
        bpm.draw(at: NSPoint(x: r - bs.width, y: (midY - bs.height / 2).rounded()))
        r -= 30 + Tokens.s2
        if let score = o.score(row) {
            NSColor(Tokens.tint(0.08)).setFill(); NSRect(x: r - 56, y: midY - 1.5, width: 56, height: 3).fill()
            NSTokens.sign.setFill(); NSRect(x: r - 56, y: midY - 1.5, width: 56 * max(0.04, min(score, 1)), height: 3).fill()
            r -= 56 + Tokens.s2
        }
        let font = Typo.nsBody(12.5)
        if let region = o.region(row) {
            // The region whole, or its first part, never a stub (QA bug 11).
            let small = Typo.nsBody(11)
            let avail = min(170, max(0, r - x - 80))
            var s = region
            if RailText.width(s, small) > avail { s = region.components(separatedBy: " · ").first ?? region }
            let a = NSAttributedString(string: s, attributes: [.font: small, .foregroundColor: NSTokens.faint])
            let w = min(a.size().width, avail)
            a.draw(with: NSRect(x: r - w, y: (midY - a.size().height / 2).rounded(), width: w, height: a.size().height),
                   options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
            r -= w + Tokens.s2
        }
        let title = NSMutableAttributedString(string: t.displayTitle, attributes: [.font: font, .foregroundColor: playing ? NSTokens.hi : NSTokens.text])
        title.append(NSAttributedString(string: "  ·  \(t.artist)", attributes: [.font: font, .foregroundColor: NSTokens.muted]))
        let p = NSMutableParagraphStyle(); p.lineBreakMode = .byTruncatingTail
        title.addAttribute(.paragraphStyle, value: p, range: NSRange(location: 0, length: title.length))
        let th = title.size().height
        title.draw(with: NSRect(x: x, y: (midY - th / 2).rounded(), width: max(0, r - x), height: th), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
    }

    // Accessibility: a row reads as "title, artist".
    override func accessibilityLabel() -> String? { owner?.track(row).map { "\($0.displayTitle), \($0.artist)" } }
}

/// A borderless SF Symbol button with its own colour (the seed's heart).
@MainActor final class SymbolButton: LKControl {
    private var symbol = "heart", size: CGFloat = 14, color = NSTokens.muted
    func set(_ s: String, size z: CGFloat, color c: NSColor) {
        guard s != symbol || z != size || c != color else { return }
        symbol = s; size = z; color = c; needsDisplay = true
    }
    override func draw(_ dirtyRect: NSRect) {
        guard let img = LKText.symbol(symbol, size, .semibold) else { return }
        let s = img.size
        tinted(img, hover && color == NSTokens.muted ? NSTokens.hi : color)
            .draw(in: NSRect(x: (bounds.width - s.width) / 2, y: (bounds.height - s.height) / 2, width: s.width, height: s.height))
    }
}

/// Body text as SwiftUI draws `Typo.body` (NSFont "Inter"; RailText's variable Inter sets ~5 % wider).
@MainActor enum SText {
    static func body(_ s: String, _ size: CGFloat, _ color: NSColor) -> NSAttributedString {
        NSAttributedString(string: s, attributes: [.font: Typo.nsBody(size), .foregroundColor: color])
    }
}
