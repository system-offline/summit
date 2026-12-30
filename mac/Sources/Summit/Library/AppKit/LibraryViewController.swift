import AppKit
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [aklib] Library + Liked in AppKit, hosted straight in the shell's kept-screens container (ShellScreens, no SwiftUI
// ancestor). Same look and behaviour as LibraryView / SongsPane (SwiftUI, still used by `AKLIB_LEGACY=1`):
// header (tabs, filter, tag filter, Tags column, tag panel, Play / Save / Shuffle), tag chips, More-like bar, Songs /
// Liked panes (summary + sort, table, A–Z strip, empty states, selection bar), tag panel on the right.
//
// Model reads go through ShellObservation (reads tracked, AppKit work outside the scope; nothing applied while hidden).
// Typing in the filter writes BrowseModel's filter and nothing else; the list comes from BrowseModel's list job
// (off the main thread on big libraries, stale queries cancelled) and lands in the table as a diffed reload.
// Not converted yet (a SwiftUI island): the tag panel.

extension ShellScreens {
    static func registerLibrary() {
        guard ProcessInfo.processInfo.environment["AKLIB_LEGACY"] == nil else { return }
        register(.library) { app, router in LibraryViewController(app: app, router: router) }
    }
}

@MainActor
final class LibraryViewController: NSViewController, ShellScreenController {
    let app: AppModel
    let router: Router
    private var browse: BrowseModel { BrowseModel.shared }
    private var library: LibraryStore { app.library }
    private var actions: LibraryActions { LibraryActions(model: app) }

    private(set) var shown = false
    private var dirty = true
    private var liked = false
    var tab: BrowseModel.Tab { liked ? .liked : browse.browseTab }

    // header
    private let header = LibHeaderView()
    private let headerLine = LKHairline()
    // body
    /// Panes' area; the Artists island's track table detaches into it (plain AppKit, no SwiftUI ancestor).
    private let content = LibContentView()
    private var chips: LibFilterChipsView?
    private let chipsLine = LKHairline(NSTokens.lineSoft)
    private let moreLike = LibMoreLikeBar()
    private let moreLikeLine = LKHairline(NSTokens.lineSoft)
    private var artists: LibArtistsPane?
    private var songs: LibSongsPane?
    private var likedPane: LibSongsPane?
    // tag panel
    private var tagPanel: TagPanelView?
    private let tagDivider = LibPaneDivider()
    private var tagPanelOpen = false
    private var tagPanelWidth = TagPanelPrefs.defaultWidth
    private var tagPanelIDs: [String] = []
    /// Shown / hidden for the SwiftUI islands (anchors, screenActive).
    let islands = LKIslandState()
    private var routeWatch: ShellObservation?
    private var modelWatch: ShellObservation?

    init(app: AppModel, router: Router) {
        self.app = app; self.router = router
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError() }

    override func loadView() {
        let v = LibRootView()
        v.owner = self
        view = v
        v.addSubview(header)
        v.addSubview(headerLine)
        v.addSubview(content)
        content.addSubview(moreLike); content.addSubview(moreLikeLine)
        content.addSubview(chipsLine)
        v.addSubview(tagDivider)
        moreLike.isHidden = true; moreLikeLine.isHidden = true; chipsLine.isHidden = true; tagDivider.isHidden = true
        header.wire(self)
        tagDivider.onWidth = { [weak self] w, done in
            guard let self else { return }
            self.tagPanelWidth = w
            if done { TagPanelPrefs.state.width = w }
            self.view.needsLayout = true
        }
        tagDivider.current = { [weak self] in self?.tagPanelWidth ?? TagPanelPrefs.defaultWidth }
        tagDivider.uiAnchor("tagpanel.divider")
        readTagPanelPrefs()
        prefsWatch = ShellObservation(read: { let p = TagPanelPrefs.state; _ = p.open; _ = p.width }, apply: { [weak self] in self?.tagPrefsChanged() })
        // Reads inside the tracking scope only; the AppKit work (which may build hosting views) outside it.
        routeWatch = ShellObservation(read: { [weak self] in _ = self?.router.route }, apply: { [weak self] in self?.watchRoute() })
        modelWatch = ShellObservation(read: { [weak self] in self?.readModel() }, apply: { [weak self] in self?.modelChanged() })
        // Made ahead of the first visit (ShellScreens.ahead, [int] Prewarm): filled in short idle steps, hidden, so the
        // visit only shows it. Each step queues the next.
        // [swshell] The header and the empty pane are steps of their own (fill was 4–5.5 ms with them). `dirty` stays true
        // until `apply()`, the last piece: a show in between fills the screen itself.
        Prewarm.next("library header") { [weak self] in
            guard let self, !self.shown else { return }
            self.header.update(self, tab: self.tab)
            Prewarm.next("library pane") { [weak self] in
            guard let self, !self.shown else { return }
            self.makePane(self.tab)
            Prewarm.next("library fill") { [weak self] in
            guard let self, !self.shown else { return }
            self.apply()
            // Laid out in a step of its own (fill + layout in one was 5 ms, over the 4 ms step budget).
            Prewarm.next("library layout") { [weak self] in
            guard let self, !self.shown else { return }
            // [aklight] Veiled (soft hide), a visible table would make every visible row in this layout (15–20 ms). Laid
            // out hidden (no rows exist yet, so none are dropped), the tables shrunk to height 0, then unhidden: the
            // "library rows" steps grow them back a few rows at a time, and the rows stay (veiled, not hidden).
            let veiled = self.view.isHiddenOrVeiled && !self.view.isHidden
            if veiled { self.view.isHidden = true }
            self.view.layoutSubtreeIfNeeded()
            if veiled {
                self.warmRows = ((self.artists?.warmScrolls ?? []) + (self.currentPane?.warmScrolls ?? [])).map { ($0, LKWarm.shrink($0)) }
                self.view.isHidden = false
            }
            // The open tab's tables: visible rows made and drawn now, so the first visit only shows them.
            Prewarm.next("library tables") { [weak self] in
                guard let self, !self.shown else { return }
                if self.warmRows.isEmpty { self.artists?.warm(); self.currentPane?.warm() } else {
                    // [aklight] A few rows per step (all at once was 15–20 ms built ahead veiled).
                    var row = 0
                    Prewarm.idle("library rows") { [weak self] in
                        guard let self else { return false }
                        guard !self.shown, let (s, full) = self.warmRows.first else { self.endWarmRows(); return false }
                        if let next = LKWarm.tableRows(s, full: full, from: row) { row = next } else { self.warmRows.removeFirst(); row = 0 }
                        return !self.warmRows.isEmpty
                    }
                }
                // Then Liked's (its own sidebar entry). (A prebuilt hidden pane used to add ~23 ms to every later
                // switch: its table's fit wrote UserDefaults.standard; TrackColumnPrefs now.)
                if ProcessInfo.processInfo.environment["AKLIB_NOLIKEDWARM"] == nil {
                    warmTabs = [.liked, .songs, .artists].filter { $0 != self.tab }
                    queueTabStep()
                }
            }
            }
            }
            }
        }
    }

    /// [aklight] Tables being grown a few rows per Prewarm step (scroll view, its full height).
    private var warmRows: [(NSScrollView, CGFloat)] = []
    /// Visited before they were all made: full height back (the rest are made in this layout).
    private func endWarmRows() {
        guard !warmRows.isEmpty else { return }
        for (s, full) in warmRows { s.setFrameSize(NSSize(width: s.frame.width, height: full)) }
        warmRows = []
        view.needsLayout = true
    }

    // MARK: show / hide

    func shellScreenDidShow() {
        endWarmRows()
        if prefsStale { followTagPrefs() }
        shown = true   // (the other tabs' rows go on being made, veiled, at idle)
        islands.shown = true
        let was = tab
        applyRoute(router.route)
        if dirty || appliedRevision != library.revision || tab != was { apply() }   // [swlib] loaded since, or Songs / Liked asked for while hidden: never the old rows
        syncTableVisibility()
    }


    func shellScreenDidHide() {
        shown = false
        islands.shown = false
        syncTableVisibility()
        // Keys (Delete, ⌘A) must never reach a hidden table.
        if let w = view.window, let r = w.firstResponder as? NSView, r.isDescendant(of: view) { w.makeFirstResponder(nil) }
    }

    // MARK: observation

    /// Route → Library or Liked, tab / artist from the route's parameter.
    private func watchRoute() {
        let r = router.route
        guard shown || dirty else { return }
        if r.screen == .library || r.screen == .liked {
            let l = r.screen == .liked
            if l != liked { liked = l; dirty = true }
            if shown { applyRoute(r); if dirty { apply() } }
        }
    }

    private func applyRoute(_ r: Route) {
        liked = r.screen == .liked || (r.screen != .library && liked)
        guard r.screen == .library else { return }
        let (t, artist) = LibraryRoute.parse(r.param)
        if let t, t != .liked, browse.browseTab != t { browse.browseTab = t }
        if let artist {
            if browse.artist != artist { browse.filter = "" }
            browse.artist = browse.artist(named: artist, in: library)?.name ?? artist
            browse.revealArtistToken += 1
        }
    }

    /// Everything the screen shows from the models (read here so the watch re-arms on exactly these).
    private func readModel() {
        _ = browse.browseTab; _ = browse.filter; _ = browse.likedFilter; _ = browse.songSort; _ = browse.trackFilter
        _ = browse.likeSeed; _ = browse.showTags; _ = browse.groupCategory; _ = browse.listToken; _ = browse.artist; _ = browse.revealArtistToken
        _ = library.revision; _ = library.liked; _ = library.artists.count; _ = library.tracks.count
        _ = app.player.currentID
        _ = TagsUI.shared.store?.revision
    }
    private func modelChanged() {
        dirty = true
        if shown { apply() }
    }

    private var prefsWatch: ShellObservation?
    private var prefsStale = false
    /// Changed on another screen (Playlists' tag panel): follows at idle, not in the frame that opened that panel.
    private func tagPrefsChanged() {
        guard Prewarm.enabled, !shown, tagPanel != nil else { followTagPrefs(); return }
        guard !prefsStale else { return }
        prefsStale = true
        Prewarm.idle("library tag panel follows") { [weak self] in
            if let self, self.prefsStale { self.followTagPrefs(); self.view.layoutSubtreeIfNeeded() }
            return false
        }
    }
    private func followTagPrefs() {
        prefsStale = false
        let p = TagPanelPrefs.state
        guard p.open != tagPanelOpen || (p.width != tagPanelWidth && !tagDivider.dragging) else { return }
        readTagPanelPrefs()
        applyTagPanel()
        view.needsLayout = true
    }
    private func readTagPanelPrefs() {
        tagPanelOpen = TagPanelPrefs.state.open
        tagPanelWidth = TagPanelPrefs.state.width
    }

    // MARK: apply

    private var appliedRevision = -1

    /// The tab's pane, empty, if there is none yet.
    private func makePane(_ tab: BrowseModel.Tab) {
        switch tab {
        case .artists: if artists == nil { artists = LibArtistsPane(owner: self); content.addSubview(artists!, positioned: .below, relativeTo: nil) }
        case .songs: if songs == nil { songs = LibSongsPane(owner: self, tab: .songs); content.addSubview(songs!, positioned: .below, relativeTo: nil) }
        case .liked: if likedPane == nil { likedPane = LibSongsPane(owner: self, tab: .liked); content.addSubview(likedPane!, positioned: .below, relativeTo: nil) }
        }
    }

    private func apply() {
        dirty = false
        appliedRevision = library.revision
        _ = view
        let tab = tab
        header.update(self, tab: tab)
        // Chips (any active tag / BPM filter).
        let active = browse.trackFilter.isActive
        if active, chips == nil {
            let c = LibFilterChipsView()
            c.uiAnchor("tagfilter.chips")
            content.addSubview(c)
            chips = c
        }
        if active, let s = TagsUI.shared.store { chips?.apply(browse.trackFilter, store: s) }
        chips?.isHidden = !active
        chipsLine.isHidden = !active
        // More like.
        let seed = tab == .songs ? browse.likeSeed : nil
        moreLike.isHidden = seed == nil; moreLikeLine.isHidden = seed == nil
        if let seed { moreLike.set(seed: seed, title: library.track(id: seed)?.title ?? "") }
        // Panes.
        makePane(tab)
        switch tab {
        case .artists: artists?.apply()
        case .songs: songs?.apply()
        case .liked: likedPane?.apply()
        }
        // The other visited panes keep their state; their lists refresh when they show again.
        for t in [BrowseModel.Tab.artists, .songs, .liked] { setPaneShown(t, t == tab) }
        syncTableVisibility()
        setPanelIDs(Array(tab == .artists ? artists?.selection ?? [] : currentPane?.selection ?? []))
        applyTagPanel()
        view.needsLayout = true
    }

    /// Tables of panes not on screen are hidden themselves too (tools and tests look at a table's own isHidden).
    /// [aklight] Soft hide: only a hidden pane's; a veiled screen or pane keeps its table (and its rows) unhidden.
    private func syncTableVisibility() {
        for p in [songs, likedPane] { p?.tablesHidden = KeptScreensHost.Container.softHide ? p!.isHidden : !shown || p!.isHidden }
    }

    private func pane(_ t: BrowseModel.Tab) -> (NSView & LibTabPane)? { t == .artists ? artists : t == .songs ? songs : likedPane }

    /// [aklight] The other tabs' panes kept veiled (soft hide), not hidden, while one shows: their tables keep their
    /// rows, and the first visit of a tab only shows it. Out of hit testing (the panes) and accessibility (the shell).
    private func setPaneShown(_ t: BrowseModel.Tab, _ on: Bool) {
        guard let p = pane(t) else { return }
        guard KeptScreensHost.Container.softHide else { p.isHidden = !on; return }
        if on { endTabRows(t); if !paneRect.isEmpty, p.frame != paneRect { p.frame = paneRect } }
        if p.isHidden { p.isHidden = false }
        if !on, let w = view.window, let r = w.firstResponder as? NSView, r.isDescendant(of: p) { w.makeFirstResponder(nil) }
        if NSView.isVeiled(p) == on { NSView.veiled(p, !on) }
    }

    /// [aklib] The tabs not on screen made ahead, one Prewarm step per piece (made / filled / laid out / a few rows).
    /// [r31] Every tab, not only Liked: the first click on Songs built its list in one go (62 ms + 12 ms). Goes on while
    /// Library shows (the panes are veiled), or a visit right after launch would leave the other tabs cold.
    private var warmTabs: [BrowseModel.Tab] = []
    private var tabStage = 0
    private var tabRows: [(NSScrollView, CGFloat)] = []
    private var tabRow = 0
    private var tabStaged = false
    private var tabListAsked = false, tabWaiting = false
    private func tabListLanded(_ t: BrowseModel.Tab) {
        guard tabWaiting, warmTabs.first == t else { return }   // else shown (and filled) meanwhile
        tabWaiting = false
        queueTabStep()
    }
    /// This tab is about to show with only some of its rows made: full height back (the rest are made in this layout).
    private func endTabRows(_ t: BrowseModel.Tab) {
        guard warmTabs.first == t else { return }
        for (s, full) in tabRows { s.setFrameSize(NSSize(width: s.frame.width, height: full)) }
        if !tabRows.isEmpty { pane(t)?.needsLayout = true }
        nextWarmTab()
    }
    private func nextWarmTab() {
        if !warmTabs.isEmpty { warmTabs.removeFirst() }
        tabStage = 0; tabRows = []; tabRow = 0; tabStaged = false; tabListAsked = false
        if tabWaiting { tabWaiting = false; queueTabStep() }   // it was shown while its list was on the way: on to the next
    }
    /// One named Prewarm step per stage, each measured on its own.
    private func queueTabStep() {
        guard let t = warmTabs.first else {
            // The tag panel too, closed: its first opening only lays it out and draws it.
            if tagPanel == nil { Prewarm.idle("library tag panel") { [weak self] in
                self?.makeTagPanel()
                Prewarm.idle("library tag panel layout") { [weak self] in self?.warmTagPanel(); return false }
                return false
            } }
            return
        }
        Prewarm.idle(t.rawValue + " " + ["make", "fill", tabStaged ? "layout" : "rows"][min(tabStage, 2)]) { [weak self] in
            guard let self else { return false }
            if self.warmTabs.first == t, !self.warmTabStep(t) { self.nextWarmTab() }
            if !self.tabWaiting { self.queueTabStep() }
            return false
        }
    }
    /// True while this tab has more to do.
    private func warmTabStep(_ t: BrowseModel.Tab) -> Bool {
        guard t != tab else { return false }   // shown meanwhile: complete already
        let soft = KeptScreensHost.Container.softHide
        switch tabStage {
        case 0:
            guard pane(t) == nil else { return false }
            makePane(t)
            setPaneShown(t, false)
            syncTableVisibility()
            layoutContent()
        case 1:
            guard let p = pane(t) else { return false }
            // Its list first, off the main thread (once: a list out of date again by then is computed in the fill).
            if t != .artists, !tabListAsked {
                tabListAsked = true
                if !browse.prepare(t, library, then: { [weak self] in self?.tabListLanded(t) }) { tabWaiting = true; return true }
            }
            if soft, !p.isHidden {
                // [aklight] Filled and laid out hidden (no rows yet), its tables shrunk to height 0, then veiled again:
                // the next steps grow them a few rows at a time (all at once was over the 4 ms step).
                p.isHidden = true   // until the next step has laid it out (a pass each: over 4 ms together)
                tabStaged = true
            }
            p.apply()
        case 2 where tabStaged:
            guard let p = pane(t) else { return false }
            tabStaged = false
            guard p.isHidden else { return false }
            p.layoutSubtreeIfNeeded()
            tabRows = p.warmScrolls.map { ($0, LKWarm.shrink($0)) }
            p.isHidden = false
        default:
            guard let p = pane(t) else { return false }
            if tabRows.isEmpty { p.warm(); return false }
            let (s, full) = tabRows[0]
            if let next = LKWarm.tableRows(s, full: full, from: tabRow) { tabRow = next } else { tabRows.removeFirst(); tabRow = 0 }
            return !tabRows.isEmpty
        }
        tabStage += 1
        return true
    }

    private var currentPane: LibSongsPane? { tab == .songs ? songs : tab == .liked ? likedPane : nil }

    func setPanelIDs(_ ids: [String]) {
        guard ids != tagPanelIDs else { return }
        tagPanelIDs = ids
        tagPanel?.set(ids: ids)
    }

    private func applyTagPanel() {
        if tagPanelOpen { makeTagPanel() }
        tagPanel?.isHidden = !tagPanelOpen
        tagDivider.isHidden = !tagPanelOpen
        header.tagPanel.active = tagPanelOpen
        view.needsLayout = true
    }
    /// Filled and laid out at its size while closed.
    private func warmTagPanel() {
        guard let p = tagPanel, !tagPanelOpen, !view.bounds.isEmpty else { return }
        let w = TagPanelPrefs.width(stored: tagPanelWidth, available: view.bounds.width)
        p.frame = NSRect(x: view.bounds.width - w, y: 48.5, width: w, height: view.bounds.height - 48.5)
        p.refresh()
        p.layoutSubtreeIfNeeded()
    }
    private func makeTagPanel() {
        if tagPanel == nil {
            let p = TagPanelView(app: app)
            p.isHidden = !tagPanelOpen
            p.set(ids: tagPanelIDs)
            p.uiAnchor("tagpanel")
            view.addSubview(p)
            tagPanel = p
        }
    }

    // MARK: layout

    func layoutRoot() {
        let b = view.bounds
        let px = 1 / max(1, view.window?.backingScaleFactor ?? 2)
        header.frame = NSRect(x: 0, y: 0, width: b.width, height: 48)
        headerLine.frame = NSRect(x: 0, y: 48, width: b.width, height: px)
        let top = 48 + px
        var right = b.width
        if tagPanelOpen, let p = tagPanel {
            let w = TagPanelPrefs.width(stored: tagPanelWidth, available: b.width)
            p.frame = NSRect(x: b.width - w, y: top, width: w, height: b.height - top)
            tagDivider.frame = NSRect(x: b.width - w - 1, y: top, width: 1, height: b.height - top)
            right = b.width - w - 1
        }
        content.frame = NSRect(x: 0, y: top, width: right, height: max(0, b.height - top))
        layoutContent()
    }

    private func layoutContent() {
        let w = content.bounds.width, px = 1 / max(1, view.window?.backingScaleFactor ?? 2)
        var y: CGFloat = 0
        if let c = chips, !c.isHidden {
            c.frame = NSRect(x: 0, y: y, width: w, height: 30); y += 30
            chipsLine.frame = NSRect(x: 0, y: y, width: w, height: px); y += px
        }
        if !moreLike.isHidden {
            moreLike.frame = NSRect(x: 0, y: y, width: w, height: 30); y += 30
            moreLikeLine.frame = NSRect(x: 0, y: y, width: w, height: px); y += px
        }
        let r = NSRect(x: 0, y: y, width: w, height: max(0, content.bounds.height - y))
        paneRect = r
        var left = false
        for t in [BrowseModel.Tab.artists, .songs, .liked] {
            guard let p = pane(t), p.frame != r else { continue }
            // [r32] A tab not on screen follows the width at idle: its rows took 2 ms of the frame that opened the tag panel.
            if Prewarm.enabled, t != tab, !p.frame.isEmpty, NSView.isVeiled(p) { left = true } else { p.frame = r }
        }
        if left, !panesFollow {
            panesFollow = true
            Prewarm.idleLater("library tabs follow") {   // [r36] not queued by the click: hidden screens were redrawn in its frame
                 [weak self] in self?.followPanes() ?? false }
        }
    }
    private var paneRect = NSRect.zero
    private var panesFollow = false
    /// One tab per step; true while more are left.
    private func followPanes() -> Bool {
        let late = [BrowseModel.Tab.artists, .songs, .liked].compactMap { pane($0) }.filter { $0.frame != paneRect }
        if let p = late.first { p.frame = paneRect; p.layoutSubtreeIfNeeded() }
        panesFollow = late.count > 1
        return panesFollow
    }

    // MARK: header actions

    var filterText: String { liked ? browse.likedFilter : browse.filter }
    func setFilter(_ s: String) {
        if liked { if browse.likedFilter != s { browse.likedFilter = s } } else if browse.filter != s { browse.filter = s }
    }

    /// Return or ↓ in the filter: the first song found is picked and the list has the keys. A big library's list comes a
    /// moment after the last letter: wait for it, unless the hand has gone elsewhere.
    func filterToList(_ tries: Int = 40) -> Bool {
        if tab == .artists { return artists?.openFirst() ?? false }
        guard let pane = currentPane else { return false }
        let r = browse.listResult(tab, library)
        if browse.listSettled(tab, library), let t = pane.displayed?.tableView, pane.tracks.count == r.tracks.count, t.numberOfRows == r.tracks.count {
            guard t.numberOfRows > 0 else { return true }
            view.window?.makeFirstResponder(t)
            t.selectRowIndexes([0], byExtendingSelection: false)
            t.scrollRowToVisible(0)
        } else if tries > 0 {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.025) { [weak self] in
                guard let self, self.header.filter.field.currentEditor() != nil else { return }
                _ = self.filterToList(tries - 1)
            }
        }
        return true
    }

    var isEmpty: Bool {
        switch tab {
        case .artists: return browse.artist.flatMap { browse.artist(named: $0, in: library) }.map { browse.tracks(of: $0, library).isEmpty } ?? true
        case .songs, .liked: return currentPane?.tracks.isEmpty ?? LibraryQueue.indices(tab, library).isEmpty
        }
    }

    /// What Play / Shuffle play: the list on show, in its shown order.
    func currentIDs() -> [String] {
        switch tab {
        case .artists:
            return browse.artist.flatMap { browse.artist(named: $0, in: library) }.map { browse.tracks(of: $0, library).map(\.id) } ?? []
        case .songs, .liked:
            if let t = currentPane?.displayed, !t.displayedTracks.isEmpty { return t.displayedTracks.map(\.id) }
            return browse.list(tab, library).tracks.map(\.id)
        }
    }
    var queueLabel: String { LibraryQueue.label(tab) }
    func play() { actions.play(currentIDs(), label: queueLabel) }
    func shuffle() { actions.shuffle(currentIDs(), label: queueLabel) }
    func save() { let ids = currentIDs(), l = queueLabel; Task { await actions.saveAsPlaylist(ids, suggested: l) } }
    func goTab(_ t: BrowseModel.Tab) {
        guard t != tab else { return }
        if t == .liked { router.go(.liked) } else { router.go(.library, t.rawValue) }
    }
    func likeDropped(_ ids: [String]) {
        let new = ids.filter { !library.isLiked($0) }
        guard !new.isEmpty else { return }
        app.undoManager.beginUndoGrouping()
        for id in new { library.setLiked(id, true) }
        app.undoManager.endUndoGrouping()
        app.toasts.show(Strings.libLikedN(new.count), undoing: app.undoManager)
    }
    func toggleTagPanel() { TagPanelPrefs.toggle() }
    func toggleTagsColumn() { browse.showTags.toggle() }

    /// The tag filter popover (SwiftUI content: low-frequency, opened on click).
    private let filterPopover = FramedPopover()
    func openTagFilter(from v: NSView) {
        if filterPopover.isShown { filterPopover.close(); return }
        if filterPopover.justClosed { return }
        let binding = Binding<TrackFilter>(get: { BrowseModel.shared.trackFilter }, set: { BrowseModel.shared.trackFilter = $0 })
        filterPopover.show(AnyView(TrackFilterPopover(filter: binding).modifier(ShellEnvironment(model: app, router: router))), from: v)
    }

    // MARK: pane callbacks

    func paneSelectionChanged(_ pane: NSView) {
        if pane === currentPane { setPanelIDs(Array(currentPane!.selection)) }
        if pane === artists, tab == .artists { setPanelIDs(Array(artists!.selection)) }
        view.needsLayout = true
    }
    var playingID: String? { app.player.currentID }
}

final class LibContentView: LKView, DetachedContentContainer {}

/// The controller's view: lays itself out through the controller (fixed frames, no constraints).
final class LibRootView: LKView {
    /// [r33] Hidden (veiled): no clicks. AppKit offers one the shown screen didn't take to the views behind it, one by one.
    override func hitTest(_ point: NSPoint) -> NSView? { NSView.isVeiled(self) ? nil : super.hitTest(point) }
    weak var owner: LibraryViewController?
    override init(frame: NSRect) {
        super.init(frame: frame)
        layer?.backgroundColor = NSTokens.bg.cgColor
    }
    required init?(coder: NSCoder) { fatalError() }
    override func layout() { super.layout(); owner?.layoutRoot() }
    override func resizeSubviews(withOldSize oldSize: NSSize) { needsLayout = true }
}

// MARK: - header

@MainActor
final class LibHeaderView: LKView {
    let artistsTab = LKTab(L("artists"))
    let songsTab = LKTab(L("lib.songsTab", en: "Songs"))
    let likedTab = LKTab(L("tab.liked"))
    let filter = LibFilterField(prompt: Strings.libFilterPrompt)
    let tagFilter = LKButton(TagFilterS.button, icon: "line.3.horizontal.decrease", compact: true)
    let tagsColumn = LKIconButton("tag", size: 12, help: TagS.columnHelp)
    let tagPanel = LKIconButton("tag.square", size: 12, help: TagPanelS.toggleHelp + "  (⌥⌘T)")
    let play = LKButton(L("playAllShort"), icon: "play.fill", kind: .primary)
    let save = LKButton(L("savePlaylist"), icon: "text.badge.plus")
    let shuffle = LKButton(L("shuffleBtn"), icon: "shuffle")
    private var lastWidth: CGFloat = -1

    func wire(_ c: LibraryViewController) {
        [artistsTab, songsTab, likedTab, filter, tagFilter, tagsColumn, tagPanel, play, save, shuffle].forEach(addSubview)
        artistsTab.action = { [weak c] in c?.goTab(.artists) }
        songsTab.action = { [weak c] in c?.goTab(.songs) }
        likedTab.action = { [weak c] in c?.goTab(.liked) }
        likedTab.onDropIDs = { [weak c] ids in c?.likeDropped(ids) }
        filter.onChange = { [weak c] s in c?.setFilter(s) }
        filter.onCommand = { [weak c] sel in
            guard let c, sel == #selector(NSResponder.insertNewline(_:)) || sel == #selector(NSResponder.moveDown(_:)) else { return false }
            return c.filterToList()
        }
        tagFilter.chevron = true
        tagFilter.tip(TagFilterS.help)
        tagFilter.action = { [weak c, weak tagFilter] in if let c, let tagFilter { c.openTagFilter(from: tagFilter) } }
        tagsColumn.action = { [weak c] in c?.toggleTagsColumn() }
        tagPanel.action = { [weak c] in c?.toggleTagPanel() }
        play.action = { [weak c] in c?.play() }
        save.action = { [weak c] in c?.save() }
        shuffle.action = { [weak c] in c?.shuffle() }
        play.tip(Strings.libPlayTip)
        filter.uiAnchor("lib.filter")
        tagFilter.uiAnchor("lib.tagFilter")
        tagsColumn.uiAnchor("lib.tagsColumn")
        tagPanel.uiAnchor("tagpanel.toggle")
    }

    func update(_ c: LibraryViewController, tab: BrowseModel.Tab) {
        let lib = c.app.library, b = BrowseModel.shared
        artistsTab.count = lib.artists.count
        songsTab.count = lib.tracks.count
        likedTab.count = lib.liked.count
        artistsTab.tip(Strings.libArtistsCount(lib.artists.count))
        songsTab.tip(L("nTracks", ["n": lib.tracks.count.formatted()]))
        likedTab.tip(L("nTracks", ["n": lib.liked.count.formatted()]) + " · " + Strings.libDropLikeTip)
        artistsTab.on = tab == .artists; songsTab.on = tab == .songs; likedTab.on = tab == .liked
        filter.set(text: c.filterText)
        filter.tip(tab == .artists ? Strings.libFilterArtistsTip : Strings.libFilterTip)
        let n = b.trackFilter.count
        tagFilter.active = n > 0
        tagFilter.trailing = n > 0 ? LKText.mono("\(n)", 10, NSTokens.tube) : nil
        tagFilter.needsDisplay = true
        tagsColumn.active = b.showTags
        let empty = c.isEmpty
        play.isEnabled = !empty; save.isEnabled = !empty; shuffle.isEnabled = !empty
        lastWidth = -1
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let w = bounds.width, h = bounds.height
        let narrow = w < 800, iconsOnly = w < 1060
        // Tabs.
        for t in [artistsTab, songsTab, likedTab] { t.showCount = !narrow }
        var x: CGFloat = 16
        for t in [artistsTab, songsTab, likedTab] {
            let tw = t.width
            t.frame = NSRect(x: x, y: 0, width: tw, height: h); x += tw + 2
        }
        let tabsEnd = x - 2
        // Right group, right to left.
        save.title = iconsOnly ? "" : L("savePlaylist")
        save.tip(iconsOnly ? L("savePlaylist") + " · " + Strings.libSaveTip : Strings.libSaveTip)
        shuffle.title = iconsOnly ? "" : L("shuffleBtn")
        shuffle.tip(iconsOnly ? L("shuffleBtn") + " · " + Strings.libShuffleTip : Strings.libShuffleTip)
        tagFilter.title = iconsOnly ? "" : TagFilterS.button
        var r = w - 16
        func place(_ v: NSView, _ vw: CGFloat, _ vh: CGFloat, gap: CGFloat) {
            r -= vw
            v.frame = NSRect(x: r, y: ((h - vh) / 2).rounded(), width: vw, height: vh)
            r -= gap
        }
        place(shuffle, shuffle.width, 28, gap: 8)
        place(save, save.width, 28, gap: 8)
        place(play, play.width, 28, gap: 12)
        place(tagPanel, tagPanel.side.width, tagPanel.side.height, gap: 12)
        place(tagsColumn, tagsColumn.side.width, tagsColumn.side.height, gap: 12)
        place(tagFilter, tagFilter.width, 22, gap: 12)
        let fw = min(240, max(100, r - tabsEnd - 8))
        place(filter, fw, 28, gap: 0)
        [play, save, shuffle, tagFilter].forEach { $0.needsDisplay = true }
    }
}

/// The filter box: FlatSearchField's look, native NSTextField entry. Each keystroke calls `onChange` (BrowseModel's
/// filter: the list job) and nothing else; Esc clears and leaves the field.
final class LibFilterField: LKView, NSTextFieldDelegate {
    let field = LibFilterTextField()
    private let glass = NSImageView()
    private let clear = NSButton()
    private let underline = CALayer()
    var onChange: (String) -> Void = { _ in }
    /// Editing commands (↓ ↑ ↩ Esc) for the owner first; true = handled.
    var onCommand: ((Selector) -> Bool)?
    private var focused = false

    init(prompt: String) {
        super.init(frame: NSRect(x: 0, y: 0, width: 220, height: 28))
        glass.image = LKText.symbol("magnifyingglass", 11, .semibold)
        field.isBordered = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.font = Typo.nsBody(12.5)
        field.textColor = NSTokens.text
        field.placeholderAttributedString = NSAttributedString(string: prompt, attributes: [.foregroundColor: NSColor.placeholderTextColor, .font: Typo.nsBody(12.5)])
        field.cell?.isScrollable = true
        field.cell?.wraps = false
        field.lineBreakMode = .byClipping
        field.delegate = self
        field.setAccessibilityLabel(prompt)
        field.box = self
        clear.isBordered = false
        clear.image = NSImage(systemSymbolName: "xmark.circle.fill", accessibilityDescription: "Clear")?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .regular))
        clear.contentTintColor = NSTokens.faint
        clear.target = self
        clear.action = #selector(clearText)
        clear.toolTip = "Clear"
        [glass, field, clear].forEach(addSubview)
        layer?.addSublayer(underline)
        refresh()
    }
    required init?(coder: NSCoder) { fatalError() }

    func tip(_ s: String) { if toolTip != s { toolTip = s } }
    func set(text: String) {
        guard field.stringValue != text, field.currentEditor() == nil || text.isEmpty else { return }
        field.stringValue = text
        refresh()
    }

    override func layout() {
        super.layout()
        let h = bounds.height
        glass.frame = CGRect(x: 8, y: (h - 14) / 2, width: 13, height: 14)
        let clearW: CGFloat = 17   // [r31] always reserved, as in FlatSearchBox: the first key must not resize the field (its editor laid out again: a dropped frame)
        clear.frame = CGRect(x: bounds.width - 8 - 13, y: (h - 14) / 2, width: 13, height: 14)
        let fh = FastLabel.lineHeight(Typo.nsBody(12.5)) + 2
        field.frame = CGRect(x: 27, y: ((h - fh) / 2).rounded(), width: max(0, bounds.width - 27 - 8 - clearW), height: fh)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        underline.frame = CGRect(x: 0, y: h - 1, width: bounds.width, height: 1)
        CATransaction.commit()
    }

    func setFocused(_ f: Bool) { focused = f; refresh() }
    private func refresh() {
        if inked != focused {   // colors only when the focus changes, not per key
            inked = focused
            CATransaction.begin(); CATransaction.setDisableActions(true)
            glass.contentTintColor = focused ? NSTokens.tube : NSTokens.faint
            layer?.backgroundColor = NSColor(Tokens.tint(focused ? 0.05 : 0.03)).cgColor
            underline.backgroundColor = (focused ? NSTokens.sign : NSTokens.line).cgColor
            CATransaction.commit()
        }
        let empty = field.stringValue.isEmpty
        if clear.isHidden != empty { clear.isHidden = empty }
    }
    private var inked: Bool?

    @objc private func clearText() { field.stringValue = ""; refresh(); onChange("") }
    func controlTextDidChange(_ n: Notification) { refresh(); onChange(field.stringValue) }
    func controlTextDidEndEditing(_ n: Notification) { setFocused(false) }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        if let c = onCommand, c(sel) { return true }
        if sel == #selector(NSResponder.cancelOperation(_:)) {
            field.stringValue = ""; refresh(); onChange("")
            window?.makeFirstResponder(nil)
            return true
        }
        return false
    }
}

final class LibFilterTextField: NSTextField {
    weak var box: LibFilterField?
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok { box?.setFocused(true) }
        return ok
    }
}

// MARK: - More like bar

final class LibMoreLikeBar: LKView {
    private let icon = NSImageView()
    private let label = LKLabel()
    let close = LKButton(L("tag.moreLikeClose", en: "Show All"), kind: .ghost, compact: true)
    override init(frame: NSRect) {
        super.init(frame: frame)
        icon.image = LKText.symbol("square.stack.3d.down.right", 10, .regular)
        icon.contentTintColor = NSTokens.sign
        [icon, label, close].forEach(addSubview)
        close.action = { BrowseModel.shared.likeSeed = nil }
        close.uiAnchor("lib.moreLike.close")
    }
    required init?(coder: NSCoder) { fatalError() }
    func set(seed: String, title: String) {
        label.set(LKText.body(L("tag.moreLikeBar", en: "More like “{t}”: the tracks sharing the most tags with it first", ["t": title]), 11, NSTokens.muted))
    }
    override func layout() {
        super.layout()
        let h = bounds.height
        icon.frame = NSRect(x: 16, y: (h - 12) / 2, width: 12, height: 12)
        let cw = close.width
        close.frame = NSRect(x: bounds.width - 16 - cw, y: (h - 22) / 2, width: cw, height: 22)
        label.place(in: NSRect(x: 16 + 12 + 8, y: 0, width: close.frame.minX - 8 - 36, height: h), font: RailText.body(11))
    }
}

// MARK: - divider

/// `PLPaneDivider`: 1 px line, 7 pt grab area; drag resizes the pane on its left (`leftPane`) or right, double-click
/// resets to `defaultWidth`.
final class LibPaneDivider: LKView {
    var onWidth: (Double, Bool) -> Void = { _, _ in }
    private(set) var dragging = false
    private var start: (x: CGFloat, w: Double)?
    var current: () -> Double = { TagPanelPrefs.defaultWidth }
    var range: ClosedRange<Double> = TagPanelPrefs.widthRange
    var defaultWidth: Double = TagPanelPrefs.defaultWidth
    let leftPane: Bool
    init(leftPane: Bool = false) {
        self.leftPane = leftPane
        super.init(frame: .zero)
        layer?.backgroundColor = NSTokens.line.cgColor
    }
    required init?(coder: NSCoder) { fatalError() }
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard !isHidden, let s = superview else { return nil }
        let p = convert(point, from: s)
        return p.x >= -3 && p.x <= 4 && p.y >= 0 && p.y <= bounds.height ? self : nil
    }
    override func resetCursorRects() { addCursorRect(bounds.insetBy(dx: -3, dy: 0), cursor: .resizeLeftRight) }
    private func width(_ e: NSEvent, _ s: (x: CGFloat, w: Double)) -> Double {
        let dx = Double(e.locationInWindow.x - s.x)
        return min(max(leftPane ? s.w + dx : s.w - dx, range.lowerBound), range.upperBound)
    }
    override func mouseDown(with e: NSEvent) {
        if e.clickCount == 2 { onWidth(defaultWidth, true); return }
        start = (e.locationInWindow.x, current()); dragging = true
        layer?.backgroundColor = NSTokens.sign.withAlphaComponent(0.6).cgColor
    }
    override func mouseDragged(with e: NSEvent) { if let s = start { onWidth(width(e, s), false) } }
    override func mouseUp(with e: NSEvent) {
        guard let s = start else { return }
        start = nil; dragging = false
        layer?.backgroundColor = NSTokens.line.cgColor
        onWidth(width(e, s), true)
    }
}

/// A Library tab's pane, as the controller prepares and shows it.
@MainActor protocol LibTabPane {
    func apply()
    func warm()
    var warmScrolls: [NSScrollView] { get }
}
extension LibSongsPane: LibTabPane {}
extension LibArtistsPane: LibTabPane {}
