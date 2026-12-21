import AppKit
import SummitKit
import SummitUI

/// [akplaylists] "Songs that fit" in AppKit (was PLBuildDrawer, SwiftUI in a hosting view): suggestions that sound like
/// the playlist (`/api/suggest`), refreshed as it changes (debounced). ＋ on hover adds, drag adds at a spot, double-click
/// previews, right-click: Add / Play next / Explore similar. Cards are plain views in a horizontal scroll view.
@MainActor final class PLBuildDrawerView: NSView {
    let app: AppModel
    private let icon = NSImageView()
    private let title = PLText.label(PLS.build, 10.5, color: NSTokens.muted, tracking: 1.6)
    private let tip = PLText.body(PLS.buildTip, 10.5, color: NSTokens.faint)
    /// Made the first time a load shows it (an NSProgressIndicator is the costliest view here).
    private var spinnerView: NSProgressIndicator?
    private var spinnerRect = NSRect.zero
    private var spinner: NSProgressIndicator {
        if let v = spinnerView { return v }
        let v = NSProgressIndicator()
        v.style = .spinning
        v.controlSize = .mini
        v.isDisplayedWhenStopped = false
        v.isHidden = true
        v.frame = spinnerRect
        spinnerView = v
        addSubview(v, positioned: .below, relativeTo: more)
        return v
    }
    private let more = PLButton(icon: "arrow.clockwise", size: 11)
    private let close = PLButton(icon: "xmark", size: 11)
    private let note = PLText.body("", 11, color: NSTokens.faint)
    /// The card row, made on the first show (the drawer is made ahead in an idle step; this halves that step).
    private var scroll: NSScrollView?
    private var strip: PLFlippedView?
    private var cards: [PLSuggestionCardView] = []

    private(set) var playlist: Playlist?
    var compact = false { didSet { if compact != oldValue { relayoutCards() } } }
    private var hits: [Track] = []
    private var loading = false { didSet { guard loading || spinnerView != nil else { return }; spinner.isHidden = !loading; if loading { spinner.startAnimation(nil) } else { spinner.stopAnimation(nil) } } }
    private var failed: String?
    private var k = 24
    private var key = ""
    private var task: Task<Void, Never>?

    init(app: AppModel) {
        self.app = app
        super.init(frame: .zero)
        icon.image = NSImage(systemSymbolName: "sparkles", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 11, weight: .regular))
        icon.contentTintColor = NSColor(Tokens.cyan)
        more.toolTip = PLS.buildMore; more.setAccessibilityLabel(PLS.buildMore)
        more.handler = { [weak self] in guard let self else { return }; self.k += 12; self.reload() }
        close.toolTip = PLS.buildHide; close.setAccessibilityLabel(PLS.buildHide)
        close.handler = { PlaylistsUI.shared.buildOpen = false }
        note.alignment = .center
        for v in [icon, title, tip, more, close, note] as [NSView] { addSubview(v) }
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    /// Show this playlist's suggestions (reloads when it, `k` or the library changed).
    func show(_ p: Playlist) {
        playlist = p
        makeScroll()
        reload()
    }

    private func makeScroll() {
        guard scroll == nil else { return }
        let scroll = NSScrollView(), strip = PLFlippedView()
        scroll.documentView = strip
        scroll.hasHorizontalScroller = true
        scroll.hasVerticalScroller = false
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.drawsBackground = false
        scroll.horizontalScrollElasticity = .allowed
        scroll.verticalScrollElasticity = .none
        scroll.appearance = NSAppearance(named: .darkAqua)
        self.scroll = scroll; self.strip = strip
        addSubview(scroll)
        needsLayout = true
    }

    private func reload() {
        guard let p = playlist else { return }
        let nk = "\(p.id):\(p.version):\(p.ids.count):\(k):\(app.library.revision)"
        guard nk != key else { return }
        key = nk
        task?.cancel()
        guard !p.ids.isEmpty else { hits = []; failed = nil; refreshBody(); return }
        let seeds = Array(p.ids.suffix(200)), have = Set(p.ids), k = self.k, space = app.library.defaultSpace
        task = Task { @MainActor [weak self] in
            // Debounce bursts of edits (drag-reorders, several adds).
            try? await Task.sleep(for: .milliseconds(250))
            guard let self, !Task.isCancelled else { return }
            self.loading = true
            defer { self.loading = false }
            do {
                let idx = try await self.app.api.suggest(ids: seeds, k: k, space: space)
                guard !Task.isCancelled else { return }
                self.hits = self.app.library.tracks(indices: idx).filter { !have.contains($0.id) }
                self.failed = nil
            } catch {
                if !Task.isCancelled { self.failed = PLS.couldntSuggest() + ": " + error.summitMessage }
            }
            self.refreshBody()
        }
        refreshBody()
    }

    private func refreshBody() {
        let text: String?
        if playlist?.ids.isEmpty ?? true { text = PLS.buildEmpty }
        else if let failed { text = failed }
        else if hits.isEmpty && !loading { text = PLS.buildNone }
        else { text = nil }
        note.isHidden = text == nil
        note.stringValue = text ?? ""
        scroll?.isHidden = text != nil
        guard text == nil, let p = playlist, let strip else { needsLayout = true; return }
        while cards.count < hits.count { let c = PLSuggestionCardView(app: app); cards.append(c); strip.addSubview(c) }
        for (i, c) in cards.enumerated() {
            c.isHidden = i >= hits.count
            if i < hits.count { c.configure(hits[i], playlist: p.id) }
        }
        relayoutCards()
    }

    private func relayoutCards() {
        guard let scroll, let strip else { return }
        let size: CGFloat = compact ? 64 : 104
        let n = min(cards.count, hits.count)
        var x = Tokens.s4
        let h = PLSuggestionCardView.height(size)
        for i in 0..<n {
            cards[i].size = size
            cards[i].frame = NSRect(x: x, y: 0, width: size, height: h)
            x += size + Tokens.s3
        }
        // SwiftUI's horizontal ScrollView centred the row (cards + s2 bottom padding) in the body's height.
        let top = max(0, (scroll.bounds.height - (h + Tokens.s2)) / 2)
        for i in 0..<n { cards[i].frame.origin.y = top }
        strip.frame = NSRect(x: 0, y: 0, width: max(x - Tokens.s3 + Tokens.s4, scroll.bounds.width), height: max(scroll.bounds.height, h + Tokens.s2))
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let w = bounds.width
        let mid: CGFloat = 15
        icon.frame = NSRect(x: Tokens.s4, y: mid - 7, width: 14, height: 14)
        let ts = PLText.fit(title)
        title.frame = NSRect(x: icon.frame.maxX + Tokens.s2 - 4, y: mid - ts.height / 2, width: ts.width, height: ts.height)
        let cb = close.intrinsicContentSize, mb = more.intrinsicContentSize
        close.frame = NSRect(x: w - Tokens.s4 - cb.width, y: mid - cb.height / 2, width: cb.width, height: cb.height)
        more.frame = NSRect(x: close.frame.minX - Tokens.s2 - mb.width, y: mid - mb.height / 2, width: mb.width, height: mb.height)
        spinnerRect = NSRect(x: more.frame.minX - Tokens.s2 - 12, y: mid - 6, width: 12, height: 12)
        spinnerView?.frame = spinnerRect
        let lh = FastLabel.lineHeight(tip.font!)
        tip.frame = NSRect(x: title.frame.maxX + Tokens.s2 - 5.5, y: mid - lh / 2, width: max(0, spinnerRect.minX - Tokens.s2 - title.frame.maxX), height: lh)
        let body = NSRect(x: 0, y: 30, width: w, height: max(0, bounds.height - 30))
        note.frame = FastLabel.centered(in: body, inset: Tokens.s4, font: note.font)
        if let scroll, let strip {
            if scroll.frame != body { scroll.frame = body; relayoutCards() }
            if strip.frame.width < w { strip.frame.size.width = w }
        }
    }
}

/// One suggestion: cover (＋ on hover), title, artist. Drag to add at a spot, double-click previews, right-click menu.
@MainActor final class PLSuggestionCardView: NSView, NSDraggingSource {
    let app: AppModel
    private let art = CALayer()
    private let titleLabel = PLText.body("", 11.5, color: NSTokens.text, weight: .medium)
    private let artistLabel = PLText.body("", 10.5, color: NSTokens.muted)
    private let plus = PLAddCircle()
    private var track: Track?
    private var playlistID = 0
    private var artID: String?
    private var artTask: Task<Void, Never>?
    private var tracking: NSTrackingArea?
    private var downAt: NSPoint?
    var size: CGFloat = 104 { didSet { if size != oldValue { needsLayout = true; artID = nil; loadArt() } } }

    init(app: AppModel) {
        self.app = app
        super.init(frame: .zero)
        wantsLayer = true
        art.contentsGravity = .resizeAspectFill
        art.masksToBounds = true
        art.backgroundColor = NSTokens.raised.cgColor
        layer?.addSublayer(art)
        addSubview(titleLabel); addSubview(artistLabel); addSubview(plus)
        plus.isHidden = true
        plus.toolTip = PLS.addThis
        plus.handler = { [weak self] in self?.add() }
        let m = NSMenu(); m.delegate = self; m.autoenablesItems = false; menu = m
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    /// Cover, 4, title, 4, artist (SwiftUI's VStack(spacing: 4)).
    static func height(_ size: CGFloat) -> CGFloat {
        size + 4 + FastLabel.lineHeight(Typo.nsBody(11.5, weight: .medium)) + 4 + FastLabel.lineHeight(Typo.nsBody(10.5))
    }
    func configure(_ t: Track, playlist pid: Int) {
        playlistID = pid
        guard t != track else { return }
        track = t
        titleLabel.stringValue = t.title
        artistLabel.stringValue = t.artist
        titleLabel.textColor = app.player.currentID == t.id ? NSTokens.hi : NSTokens.text
        toolTip = "\(t.artist) – \(t.title)\n" + L("rowTip")
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel("\(t.artist) – \(t.title)")
        loadArt()
    }

    private func loadArt() {
        guard let id = track?.id, id != artID else { return }
        artID = id
        artTask?.cancel()
        let scale = window?.backingScaleFactor ?? 2
        let px = Int(size * scale)
        art.contentsScale = scale
        let cache = app.art
        if let hit = cache.cached(id, pixels: px) { art.contents = hit; return }
        art.contents = PLNoteArt.image(size, scale: scale)
        artTask = Task { @MainActor [weak self] in
            let img = await cache.image(id, pixels: px)
            guard !Task.isCancelled, let self, self.artID == id else { return }
            self.art.contents = img ?? PLNoteArt.image(self.size, scale: scale)
        }
    }

    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        art.frame = CGRect(x: 0, y: 0, width: size, height: size)
        art.cornerRadius = Tokens.radius
        CATransaction.commit()
        plus.frame = NSRect(x: size - 29, y: size - 29, width: 24, height: 24)
        let th = FastLabel.lineHeight(titleLabel.font!), ah = FastLabel.lineHeight(artistLabel.font!)
        titleLabel.frame = NSRect(x: -2, y: size + 4, width: size + 4, height: th)   // SwiftUI VStack(spacing: 4)
        artistLabel.frame = NSRect(x: -2, y: size + 4 + th + 4, width: size + 4, height: ah)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { plus.isHidden = false }
    override func mouseExited(with e: NSEvent) { plus.isHidden = true }

    private func add() {
        guard let t = track else { return }
        PlaylistActions.add([t.id], to: playlistID, store: app.playlists, toasts: app.toasts)
    }

    override func mouseDown(with e: NSEvent) {
        if e.clickCount == 2, let t = track { app.player.play(id: t.id); return }
        downAt = e.locationInWindow
    }
    override func mouseDragged(with e: NSEvent) {
        guard let d = downAt, let t = track, hypot(e.locationInWindow.x - d.x, e.locationInWindow.y - d.y) > 3 else { return }
        downAt = nil
        let item = NSDraggingItem(pasteboardWriter: TrackDrag.pasteboardItem(ids: [t.id], titles: "\(t.artist) – \(t.title)"))
        let img = NSImage(size: NSSize(width: size, height: size))
        if let cg = art.contents { img.addRepresentation(NSBitmapImageRep(cgImage: cg as! CGImage)) }
        item.setDraggingFrame(NSRect(x: 0, y: 0, width: size, height: size), contents: img)
        beginDraggingSession(with: [item], event: e, source: self)
    }
    override func mouseUp(with e: NSEvent) { downAt = nil }
    nonisolated func draggingSession(_ s: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation { .copy }
}

extension PLSuggestionCardView: NSMenuDelegate {
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let t = track else { return }
        let pid = playlistID, app = app
        let items: [TrackMenuItem] = [
            .action(PLS.addThis) { PlaylistActions.add([t.id], to: pid, store: app.playlists, toasts: app.toasts) },
            .action(PLS.playNext) { app.player.playNext([t.id]) },
            .action(PLS.exploreSimilar) { PlaylistActions.explore(t.id, model: app) },
        ]
        for i in items { menu.addItem(TrackMenuItem.nsMenuItem(i)) }
    }
}

/// The ＋ on a hovered suggestion: a tube-coloured circle with an ink plus.
@MainActor final class PLAddCircle: NSButton {
    var handler: (() -> Void)?
    init() {
        super.init(frame: .zero)
        isBordered = false
        title = ""
        target = self
        action = #selector(fire)
        setAccessibilityLabel(PLS.addThis)
    }
    required init?(coder: NSCoder) { fatalError() }
    @objc private func fire() { handler?() }
    private static let plusImg = NSImage(systemSymbolName: "plus", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 12, weight: .bold))
    override func draw(_ dirtyRect: NSRect) {
        NSTokens.tube.setFill()
        NSBezierPath(ovalIn: bounds).fill()
        if let i = Self.plusImg {
            let t = NSImage(size: i.size, flipped: false) { r in i.draw(in: r); NSColor(Tokens.ink).set(); r.fill(using: .sourceAtop); return true }
            t.draw(in: NSRect(x: (bounds.width - i.size.width) / 2, y: (bounds.height - i.size.height) / 2, width: i.size.width, height: i.size.height))
        }
    }
}
