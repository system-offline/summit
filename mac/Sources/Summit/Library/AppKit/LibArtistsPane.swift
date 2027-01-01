import AppKit
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [aklib] Library › Artists in AppKit (ArtistsPane's look): the A–Z artist list (ArtistList's NSTableView, driven
// directly), a resizable divider, the open artist's header (cover, kicker, name, counts, Add to playlist…) and their
// songs (TrackTableController), the selection bar, empty states.

@MainActor
final class LibArtistsPane: LKView {
    private weak var owner: LibraryViewController?
    private var app: AppModel? { owner?.app }
    private var browse: BrowseModel { BrowseModel.shared }

    private let listCoordinator = ArtistList.Coordinator()
    private let list: NSScrollView
    private let divider = LibPaneDivider(leftPane: true)
    private var listWidth: Double

    private let detail = LKView()
    private let cover = LibCoverView()
    private let kicker = LKLabel()
    private let name = LKLabel()
    private let info = LKLabel()
    private let addTo = LibLinkButton(L("ctx.addpl"))
    private let headerLine = LKHairline()
    private let table: TrackTableController
    private let selBar = LibSelectionBar()
    private let empty = LKEmptyState()

    private(set) var selection = Set<String>()
    private var tracks: [Track] = []
    private var openID: String?
    private var showDetail = false
    private var revealToken = -1

    static let widthKey = "library.artistsWidth"

    init(owner: LibraryViewController) {
        self.owner = owner
        listWidth = LibPrefs.object(Self.widthKey) as? Double ?? 300
        list = ArtistList.makeScroll(listCoordinator)
        listCoordinator.model = owner.app
        var spec = TrackTableSpec(columns: [.index, .liked, .title, .album, .bpm, .key, .time], autosaveName: "library.artist")
        spec.onSelect = nil
        table = TrackTableController(spec)
        super.init(frame: .zero)
        layer?.backgroundColor = NSTokens.bg.cgColor
        [list, divider, detail, empty].forEach(addSubview)
        [cover, kicker, name, info, addTo, headerLine, table.view, selBar].forEach(detail.addSubview)
        name.shadow = { let s = NSShadow(); s.shadowColor = NSTokens.sign.withAlphaComponent(0.5); s.shadowBlurRadius = 6; return s }()
        name.wantsLayer = true
        kicker.set(LKText.label(Strings.libArtistKicker, 9.5, NSTokens.sign, tracking: 2))
        cover.toolTip = Strings.libArtistDragTip
        addTo.tip(L("addToPl").replacingOccurrences(of: "＋ ", with: ""))
        addTo.action = { [weak self] in
            guard let self, let app = self.app else { return }
            let ids = self.tracks.map(\.id)
            SummitMenu.popUp(LibraryActions(model: app).addToPlaylistItems(ids), in: self.addTo)
        }
        cover.dragIDs = { [weak self] in self?.tracks.map(\.id) ?? [] }
        divider.onWidth = { [weak self] w, done in
            guard let self else { return }
            self.listWidth = w
            if done { LibPrefs.set(w, Self.widthKey) }
            self.needsLayout = true
        }
        divider.current = { [weak self] in self?.listWidth ?? 300 }
        divider.range = 200...520
        divider.defaultWidth = 300
        selBar.onClear = { [weak self] in self?.setSelection([]) }
        empty.isHidden = true
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Veiled (kept under the shown tab): takes no clicks.
    override func hitTest(_ point: NSPoint) -> NSView? { NSView.isVeiled(self) ? nil : super.hitTest(point) }

    func apply() {
        guard let app else { return }
        let library = app.library
        let shown = browse.filterArtists(library, browse.filter)
        if browse.artist == nil || browse.artist(named: browse.artist!, in: library) == nil, let first = shown.first {
            // (ArtistsPane's onAppear) open the first one; written next turn, not inside this update.
            DispatchQueue.main.async { [weak app] in
                let b = BrowseModel.shared
                guard let app, b.artist == nil || b.artist(named: b.artist!, in: app.library) == nil else { return }
                b.artist = first.name
            }
        }
        let open = browse.artist.flatMap { browse.artist(named: $0, in: library) } ?? shown.first
        listCoordinator.model = app
        listCoordinator.update(ArtistList(artists: shown, openID: open?.id, revealToken: browse.revealArtistToken) { [weak owner] a in
            let b = BrowseModel.shared
            guard a.name != b.artist else { return }
            b.artist = a.name
            owner?.router.go(.library, LibraryRoute.artist(a.name))
        })
        if open?.id != openID {
            openID = open?.id
            selection = []
            table.update { $0.sort = nil; $0.selection = [] }
        }
        showDetail = open != nil
        if let open {
            tracks = browse.tracks(of: open, library)
            let albums = Set(tracks.map(\.album).filter { !$0.isEmpty }).count
            let dur = tracks.reduce(0) { $0 + $1.dur }
            name.set(NSAttributedString(string: open.name, attributes: [.font: Self.displayFont, .foregroundColor: NSTokens.hi]))
            name.setAccessibilityLabel(open.name)
            info.set(LKText.body([L("nTracks", ["n": tracks.count.formatted()]), albums > 0 ? L("nAlbums", ["n": albums.formatted()]) : nil,
                                   Track.format(seconds: Double(dur))].compactMap { $0 }.joined(separator: " · "), 11, NSTokens.muted))
            cover.set(ids: ArtistsPane.coverCandidates(tracks), cache: app.art)
            let label = open.name
            table.update { s in
                s.tracks = tracks
                s.selection = selection
                s.playingID = app.player.currentID
                s.onSelect = { [weak self] sel in self?.selectionFromTable(sel) }
                s.onActivate = { [weak app] t, list in if let app { LibraryActions(model: app).play(t, in: list, label: label) } }
                s.onToggleLike = { [weak app] t in app?.library.toggleLike(t.id) }
                s.menu = { [weak app] ids in app.map { LibraryActions(model: $0).menu(ids) } ?? [] }
            }
            empty.isHidden = true
        } else {
            tracks = []
            if shown.isEmpty && !browse.filter.isEmpty {
                empty.set(L("noMatches"), symbol: "line.3.horizontal.decrease", message: Strings.libNoMatchMsg, actionTitle: Strings.libClearFilter) {
                    BrowseModel.shared.filter = ""
                }
            } else {
                empty.set(L("pickArtist"), symbol: "person.2", message: Strings.libPickArtistMsg, actionTitle: nil, action: nil)
            }
            empty.isHidden = false
        }
        detail.isHidden = !showDetail
        updateSelectionBar()
        needsLayout = true
    }

    /// Return or ↓ in the filter: the first artist found is opened, and the artist list has the keys.
    func openFirst() -> Bool {
        guard let app else { return false }
        guard let a = browse.filterArtists(app.library, browse.filter).first else { return true }
        if a.name != browse.artist {
            browse.artist = a.name
            owner?.router.go(.library, LibraryRoute.artist(a.name))
        }
        if let t = listCoordinator.table { window?.makeFirstResponder(t) }
        return true
    }

    /// Made ahead (hidden): both tables' visible rows made and drawn.
    func warm() {
        layoutSubtreeIfNeeded()
        LKWarm.table(list)
        if showDetail { LKWarm.table(table.view) }
    }
    /// [aklight] The tables `warm` fills, for a few rows per Prewarm step (LibraryViewController).
    var warmScrolls: [NSScrollView] { [list] + (showDetail ? [table.view] : []) }

    static let displayFont: NSFont = NSFont(name: "Michroma", size: 20) ?? .systemFont(ofSize: 20)

    private func selectionFromTable(_ s: Set<String>) {
        selection = s
        updateSelectionBar()
        owner?.paneSelectionChanged(self)
    }
    func setSelection(_ s: Set<String>) {
        selection = s
        table.update { $0.selection = s }
        updateSelectionBar()
        owner?.paneSelectionChanged(self)
    }
    private func updateSelectionBar() {
        let on = selection.count > 1
        if on, let app { selBar.set(ids: tracks.map(\.id).filter(selection.contains), app: app) }
        if selBar.isHidden == on { selBar.isHidden = !on; needsLayout = true }
    }

    override func layout() {
        super.layout()
        let b = bounds
        let lw = CGFloat(min(max(listWidth, 200), 520))
        list.frame = NSRect(x: 0, y: 0, width: lw, height: b.height)
        divider.frame = NSRect(x: lw, y: 0, width: 1, height: b.height)
        let r = NSRect(x: lw + 1, y: 0, width: max(0, b.width - lw - 1), height: b.height)
        detail.frame = r
        empty.frame = r
        // Header: 16 pt padding top / bottom, 24 pt sides, 72 pt cover.
        let w = r.width, px = 1 / max(1, window?.backingScaleFactor ?? 2)
        let headH: CGFloat = 16 + 72 + 16
        cover.frame = NSRect(x: 24, y: 16, width: 72, height: 72)
        let aw = addTo.width
        addTo.frame = NSRect(x: w - 24 - aw, y: (headH - 22) / 2, width: aw, height: 22)
        let tx: CGFloat = 24 + 72 + 16, tw = max(0, addTo.frame.minX - 16 - tx)
        // Three lines, 5 pt apart, centred on the cover.
        let kh = FastLabel.lineHeight(RailText.label(9.5)), nh = FastLabel.lineHeight(Self.displayFont), ih = FastLabel.lineHeight(RailText.body(11))
        var y = ((headH - (kh + nh + ih + 10)) / 2).rounded()
        kicker.place(in: NSRect(x: tx, y: y, width: tw, height: kh), font: RailText.label(9.5)); y += kh + 5
        name.place(in: NSRect(x: tx, y: y, width: tw, height: nh), font: Self.displayFont); y += nh + 5
        info.place(in: NSRect(x: tx, y: y, width: tw, height: ih), font: RailText.body(11))
        headerLine.frame = NSRect(x: 0, y: headH, width: w, height: px)
        let barH: CGFloat = selBar.isHidden ? 0 : 39
        table.view.frame = NSRect(x: 0, y: headH + px, width: w, height: max(0, r.height - headH - px - barH))
        if !selBar.isHidden { selBar.frame = NSRect(x: 0, y: r.height - 39, width: w, height: 39) }
    }
}

/// The open artist's cover: the first of their songs that has art (ArtCache, decoded off the main thread); a
/// faint note on a raised square until then. Drag it to add all their songs.
final class LibCoverView: LKView, NSDraggingSource {
    private let image = CALayer()
    private let note = NSImageView()
    private var ids: [String] = []
    private var task: Task<Void, Never>?
    var dragIDs: () -> [String] = { [] }

    override init(frame: NSRect) {
        super.init(frame: frame)
        layer?.backgroundColor = NSTokens.raised.cgColor
        layer?.masksToBounds = true
        image.contentsGravity = .resizeAspectFill
        layer?.addSublayer(image)
        note.image = LKText.symbol("music.note", 72 * 0.32, .light)
        note.contentTintColor = NSTokens.faint
        addSubview(note)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        image.frame = bounds
        CATransaction.commit()
        let s = note.image?.size ?? .zero
        note.frame = NSRect(x: (bounds.width - s.width) / 2, y: (bounds.height - s.height) / 2, width: s.width, height: s.height)
    }

    func set(ids new: [String], cache: ArtCache?) {
        guard new != ids else { return }
        ids = new
        task?.cancel()
        image.contents = nil
        note.isHidden = false
        guard let cache, !new.isEmpty else { return }
        let px = Int(72 * (window?.backingScaleFactor ?? 2))
        if let hit = cache.cached(new[0], pixels: px) { show(hit); return }
        task = Task { @MainActor [weak self] in
            for id in new {
                if let img = await cache.image(id, pixels: px) { guard !Task.isCancelled else { return }; self?.show(img); return }
                if Task.isCancelled { return }
            }
        }
    }
    private func show(_ img: CGImage) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        image.contents = img
        CATransaction.commit()
        note.isHidden = true
    }

    override func mouseDragged(with e: NSEvent) {
        let ids = dragIDs()
        guard !ids.isEmpty else { return }
        let item = NSDraggingItem(pasteboardWriter: TrackDrag.pasteboardItem(ids: ids, titles: ""))
        item.setDraggingFrame(bounds, contents: image.contents.map { NSImage(cgImage: $0 as! CGImage, size: bounds.size) })
        beginDraggingSession(with: [item], event: e, source: self)
    }
    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation { .copy }
}

/// A borderless menu button drawn as tinted text (SwiftUI's `Menu` with `.borderlessButton`).
final class LibLinkButton: LKControl {
    let font: NSFont
    init(_ title: String, font: NSFont = .systemFont(ofSize: NSFont.systemFontSize)) {
        self.font = font
        super.init(frame: .zero)
        self.title = title
        setAccessibilityRole(.popUpButton)
        setAccessibilityLabel(title)
    }
    required init?(coder: NSCoder) { fatalError() }
    private var text: NSAttributedString {
        NSAttributedString(string: title, attributes: [.font: font,
                                                       .foregroundColor: NSTokens.sign.withAlphaComponent(pressed ? 0.6 : 1)])
    }
    var width: CGFloat { text.size().width.rounded(.up) + 4 }
    override func draw(_ dirtyRect: NSRect) {
        let a = text, s = a.size()
        a.draw(at: NSPoint(x: 2, y: ((bounds.height - s.height) / 2).rounded()))
    }
}
