import AppKit
import QuartzCore
import SummitKit
import SummitUI

/// [akshell] The bottom bar in AppKit. Outside Perform / Lighting: now playing (art, title / artist / facts, like, add
/// to playlist) · transport + scrubber · queue position + volume. On Perform / Lighting: both decks' title and time
/// left (`PerformPlayerStrip`'s look). Frames only; the clock moves the scrubber and the two time labels (layer /
/// string changes, no layout); a track change re-frames the bar's own views.
@MainActor final class ShellPlayerArea: NSView {
    private let model: AppModel
    let bar: ShellPlayerBarView
    let strip: ShellPerformStripView
    private var loop: ShellObservation?
    override var isFlipped: Bool { true }

    init(model: AppModel) {
        self.model = model
        bar = ShellPlayerBarView(model: model)
        strip = ShellPerformStripView(model: model)
        super.init(frame: NSRect(x: 0, y: 0, width: 1300, height: Tokens.playerBarHeight))
        wantsLayer = true
        layer?.backgroundColor = NSTokens.panel.cgColor
        addSubview(bar); addSubview(strip)
        let r = model.router
        loop = ShellObservation(read: { _ = r.screen }, apply: { [weak self] in
            guard let self else { return }
            let perf = r.screen == .perform || r.screen == .lighting   // Lighting plays the decks too
            self.bar.isHidden = perf
            self.strip.isHidden = !perf
            self.strip.active = perf
        })
    }
    required init?(coder: NSCoder) { fatalError() }
    override func layout() {
        super.layout()
        if bar.frame != bounds { bar.frame = bounds }
        if strip.frame != bounds { strip.frame = bounds }
    }
}

// MARK: - normal player bar

@MainActor final class ShellPlayerBarView: NSView {
    private let model: AppModel
    private let art = ShellArtView(size: 44)
    private let info = ShellNowPlayingInfo()
    private let like = ShellIconButton(symbol: "heart", size: 12)
    private let add = ShellAddToPlaylistButton.PopButton()
    private let prev = ShellIconButton(symbol: "backward.fill", size: 12)
    private let play = ShellPlayButton()
    private let next = ShellIconButton(symbol: "forward.fill", size: 12)
    private let elapsed = ShellPlayerBarView.timeLabel(.right)
    private let total = ShellPlayerBarView.timeLabel(.left)
    private let scrubber = ShellScrubber()
    private let queueLabel = NSTextField(labelWithString: "")
    private let queuePos = NSTextField(labelWithString: "")
    private let speaker = NSImageView()
    private let volume = PerformLiveFaderView(frame: NSRect(x: 0, y: 0, width: 96, height: 18))
    private var loops: [ShellObservation] = []
    private var trackID: String?
    override var isFlipped: Bool { true }

    static func timeLabel(_ a: NSTextAlignment) -> NSTextField {
        let l = NSTextField(labelWithString: "0:00")
        l.font = LiveFont.mono(10)
        l.textColor = NSTokens.muted
        l.alignment = a
        l.lineBreakMode = .byClipping
        return l
    }

    init(model: AppModel) {
        self.model = model
        super.init(frame: NSRect(x: 0, y: 0, width: 1300, height: Tokens.playerBarHeight))
        let p = model.player, lib = model.library
        art.cache = model.art
        info.onDoubleClick = { [weak model] in
            guard let model, let t = model.player.current else { return }
            model.router.go(.map, "track:\(t.index)")
        }
        info.menuItems = { [weak model] in model?.player.current.map { model?.trackMenu([$0.id]) ?? [] } ?? [] }
        like.action = { [weak model] in if let id = model?.player.current?.id { model?.library.toggleLike(id) } }
        add.isBordered = false
        add.image = NSImage(systemSymbolName: "plus", accessibilityDescription: L("addToPl").replacingOccurrences(of: "＋ ", with: ""))?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .semibold))
        add.contentTintColor = NSTokens.muted
        add.toolTip = L("addToPl").replacingOccurrences(of: "＋ ", with: "")
        add.item = { [weak model] in
            guard let model, let id = model.player.current?.id else { return .divider }
            return model.addToPlaylistSubmenu([id])
        }
        prev.action = { p.previous() }
        prev.help = "Previous  (⌘←)"
        next.action = { p.next() }
        next.help = "Next  (⌘→)"
        play.action = { p.toggle() }
        scrubber.onSeek = { p.seek(fraction: $0) }
        for l in [queueLabel] { l.font = Typo.nsBody(11); l.textColor = NSTokens.muted; l.alignment = .right; l.lineBreakMode = .byTruncatingTail }
        queuePos.font = LiveFont.mono(10); queuePos.textColor = NSTokens.faint; queuePos.alignment = .right
        speaker.imageScaling = .scaleNone
        speaker.contentTintColor = NSTokens.muted
        volume.vertical = false
        volume.range = 0...1
        volume.defaultValue = 0.8
        volume.reset = .lowersOnly
        volume.color = NSTokens.sign
        volume.label = "Volume"
        volume.toolTip = "Volume  (⌘↑ / ⌘↓)"
        volume.get = { p.volume }
        volume.set = { p.volume = $0 }
        [art, info, like, add, prev, play, next, elapsed, scrubber, total, queueLabel, queuePos, speaker, volume].forEach(addSubview)

        loops.append(ShellObservation(read: {
            _ = p.current; _ = p.current?.liked; _ = p.isPlaying; _ = p.queue.count; _ = p.position; _ = p.queueLabel
            _ = p.hasNext; _ = lib.revision
        }, apply: { [weak self] in self?.update() }))
        loops.append(ShellObservation(read: { _ = p.clock.time; _ = p.clock.duration }, apply: { [weak self] in self?.tick() }))
        loops.append(ShellObservation(read: { _ = p.volume }, apply: { [weak self] in
            guard let self else { return }
            let sym = p.volume == 0 ? "speaker.slash" : "speaker.wave.2"
            if self.speakerSymbol != sym {
                self.speakerSymbol = sym
                self.speaker.image = NSImage(systemSymbolName: sym, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 11, weight: .regular))
            }
            self.volume.invalidateDrawn(); self.volume.render(PerformModel.shared)
        }))
    }
    required init?(coder: NSCoder) { fatalError() }
    private var speakerSymbol = ""

    private func update() {
        let p = model.player
        let t = p.current
        if t?.id != trackID { trackID = t?.id; art.id = t?.id }
        info.set(track: t)
        like.isHidden = t == nil
        add.isHidden = t == nil
        if let t {
            like.setSymbol(t.liked ? "heart.fill" : "heart")
            like.active = t.liked
            like.help = (t.liked ? L("tm.unlike", en: "Unlike") : L("like")) + "  (⌘L)"
        }
        prev.isEnabled = t != nil
        next.isEnabled = p.hasNext
        play.playing = p.isPlaying
        play.isEnabled = !p.queue.isEmpty
        let dim: CGFloat = t == nil ? 0.4 : 1
        for v in [elapsed, scrubber, total] as [NSView] where v.alphaValue != dim { v.alphaValue = dim }
        if let pos = p.position, p.queue.count > 1 || p.queueLabel != nil {
            queuePos.stringValue = "\(pos + 1) / \(p.queue.count)"
            queueLabel.stringValue = p.queueLabel ?? ""
            queuePos.isHidden = false
            queueLabel.isHidden = p.queueLabel == nil
        } else {
            queuePos.isHidden = true; queueLabel.isHidden = true
        }
        needsLayout = true
        tick()
    }

    private func tick() {
        let c = model.player.clock
        let a = Track.format(seconds: c.time), b = Track.format(seconds: c.duration)
        if elapsed.stringValue != a { elapsed.stringValue = a }
        if total.stringValue != b { total.stringValue = b }
        scrubber.progress = c.progress
    }

    override func layout() {
        super.layout()
        let W = bounds.width, H = bounds.height, pad = Tokens.s4
        // Left (180…320 wide): art, the three lines, like, +.
        let has = model.player.current != nil
        let btns: CGFloat = has ? 12 + like.side.width + 12 + 16 : 0
        let leftW: CGFloat = min(320, max(180, W - pad * 2 - pad * 2 - 140))
        art.frame = CGRect(x: pad, y: (H - 44) / 2, width: 44, height: 44)
        let ix = pad + 44 + 12
        let iw = max(0, leftW - 44 - 12 - btns)
        info.frame = CGRect(x: ix, y: (H - info.height) / 2, width: iw, height: info.height)
        var bx = ix + iw
        if has {
            bx += 12
            like.frame = CGRect(x: bx, y: (H - like.side.height) / 2, width: like.side.width, height: like.side.height)
            bx += like.side.width + 12
            add.frame = CGRect(x: bx, y: (H - 16) / 2, width: 16, height: 16)
        }
        // Right (140…260, trailing): queue, speaker, volume. The left side (priority) gets its 320 first, then the
        // right and the centre share what's left (HStack: the right side's frame tops out at 260).
        let rest = W - pad * 2 - leftW - pad * 2
        let rightW: CGFloat = min(260, max(140, rest / 2))
        var rx = W - pad - 96
        volume.frame = CGRect(x: rx, y: (H - 18) / 2, width: 96, height: 18)
        rx -= 8 + 18
        speaker.frame = CGRect(x: rx, y: (H - 16) / 2, width: 18, height: 16)
        if !queuePos.isHidden {
            rx -= 8
            let qw: CGFloat = 120
            let lines: CGFloat = queueLabel.isHidden ? 13 : 13 + 1 + 14
            var y = (H - lines) / 2
            if !queueLabel.isHidden { queueLabel.frame = CGRect(x: rx - qw, y: y, width: qw, height: 14); y += 15 }
            queuePos.frame = CGRect(x: rx - qw, y: y, width: qw, height: 13)
        }
        // Centre (≤ 560, centred between left and right): transport over the scrubber row.
        let cx0 = pad + leftW + pad, cx1 = W - pad - rightW - pad
        let cw = min(560, max(0, cx1 - cx0))
        let cx = cx0 + (cx1 - cx0 - cw) / 2
        let rowH: CGFloat = 14, transH: CGFloat = 30, gap: CGFloat = 2
        let top = (H - transH - gap - rowH) / 2
        let mid = cx + cw / 2
        play.frame = CGRect(x: mid - 15, y: top, width: 30, height: 30)
        prev.frame = CGRect(x: mid - 15 - 12 - prev.side.width, y: top + (30 - prev.side.height) / 2, width: prev.side.width, height: prev.side.height)
        next.frame = CGRect(x: mid + 15 + 12, y: top + (30 - next.side.height) / 2, width: next.side.width, height: next.side.height)
        let ry = top + transH + gap
        elapsed.frame = CGRect(x: cx, y: ry, width: 40, height: rowH)
        total.frame = CGRect(x: cx + cw - 40, y: ry, width: 40, height: rowH)
        scrubber.frame = CGRect(x: cx + 40 + 8, y: ry, width: max(0, cw - 96), height: rowH)
    }
}

/// Title / artist / facts (BPM · key · FORMAT): double-click shows the track on the map, right-click the track menu.
@MainActor final class ShellNowPlayingInfo: NSView {
    var onDoubleClick: () -> Void = {}
    var menuItems: () -> [TrackMenuItem] = { [] }
    private let title = NSTextField(labelWithString: "")
    private let artist = NSTextField(labelWithString: "")
    private let facts = NSTextField(labelWithString: "")
    private var currentTrack: Track?
    private let practiceNotes = NoteObservers()
    private(set) var natural: CGFloat = 0
    private(set) var height: CGFloat = 34
    override var isFlipped: Bool { true }
    override init(frame: NSRect) {
        super.init(frame: frame)
        title.font = Typo.nsBody(13, weight: .medium)
        artist.font = Typo.nsBody(11)
        artist.textColor = NSTokens.muted
        facts.font = LiveFont.mono(10)
        facts.textColor = NSTokens.faint
        for l in [title, artist, facts] { l.lineBreakMode = .byTruncatingTail; l.cell?.truncatesLastVisibleLine = true; addSubview(l) }
        menu = SummitMenu.lazy { [weak self] in self?.menuItems() ?? [] }
        practiceNotes.on(PracticeMode.changedNotification, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.set(track: self.currentTrack)
            }
        }
    }
    required init?(coder: NSCoder) { fatalError() }
    func set(track t: Track?) {
        currentTrack = t
        title.stringValue = t?.title ?? L("np.none", en: "Nothing playing")
        title.textColor = t == nil ? NSTokens.faint : NSTokens.hi
        artist.stringValue = t?.artist ?? L("player.dblClickToPlay", en: "Double-click a track to play it")
        if let t {
            facts.stringValue = [PracticeMode.shared.enabled ? nil : t.bpm.map { "\($0) BPM" }, t.key, t.ext.isEmpty ? nil : t.ext.uppercased()].compactMap { $0 }.joined(separator: " · ")
        }
        facts.isHidden = t == nil
        toolTip = t.map { _ in L("np.goTo", en: "Double-click: show on the map · right-click: more") }
        var m: CGFloat = 0
        for l in [title, artist, facts] where !l.isHidden { m = max(m, l.attributedStringValue.size().width) }
        natural = ceil(m) + 4
        let two: CGFloat = 32, three: CGFloat = 47
        height = facts.isHidden ? two : three
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let w = bounds.width
        title.frame = CGRect(x: -2, y: 0, width: w + 4, height: 16)
        artist.frame = CGRect(x: -2, y: 18, width: w + 4, height: 14)
        facts.frame = CGRect(x: -2, y: 34, width: w + 4, height: 13)
    }
    override func mouseDown(with e: NSEvent) { if e.clickCount == 2 { onDoubleClick() } }
}

/// Cover art (ArtView's look): the raised square with a note until the image is in.
@MainActor final class ShellArtView: NSView {
    var cache: ArtCache?
    var id: String? { didSet { if id != oldValue { load() } } }
    private let note = NSImageView()
    private let size: CGFloat
    private var task: Task<Void, Never>?
    init(size: CGFloat) {
        self.size = size
        super.init(frame: NSRect(x: 0, y: 0, width: size, height: size))
        wantsLayer = true
        layer?.backgroundColor = NSTokens.raised.cgColor
        layer?.contentsGravity = .resizeAspectFill
        layer?.masksToBounds = true
        note.image = NSImage(systemSymbolName: "music.note", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: size * 0.32, weight: .light))
        note.contentTintColor = NSTokens.faint
        note.imageScaling = .scaleNone
        addSubview(note)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func layout() { super.layout(); note.frame = bounds }
    private func show(_ img: CGImage?) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer?.contents = img
        CATransaction.commit()
        note.isHidden = img != nil
    }
    private func load() {
        task?.cancel()
        guard let id, let cache else { show(nil); return }
        let px = Int(size * (window?.backingScaleFactor ?? 2))
        if let hit = cache.cached(id, pixels: px) { show(hit); return }
        show(nil)
        task = Task { [weak self] in
            let img = await cache.image(id, pixels: px)
            guard !Task.isCancelled, let self, self.id == id else { return }
            self.show(img)
        }
    }
}

/// The round play / pause button (PlayButton's look): tube disc, ink symbol, sign-blue glow; brighter on hover.
@MainActor final class ShellPlayButton: NSView {
    var action: () -> Void = {}
    var playing = false { didSet { if playing != oldValue { restyle() } } }
    var isEnabled = true { didSet { if isEnabled != oldValue { restyle() } } }
    private let disc = CALayer()
    private let symbol = NSImageView()
    private var hover = false { didSet { if hover != oldValue { restyle() } } }
    private var tracking: NSTrackingArea?
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.masksToBounds = false
        disc.cornerRadius = 15
        disc.shadowOffset = .zero
        disc.shadowOpacity = 1
        layer?.addSublayer(disc)
        symbol.imageScaling = .scaleNone
        symbol.contentTintColor = NSColor(Tokens.ink)
        addSubview(symbol)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        restyle()
    }
    required init?(coder: NSCoder) { fatalError() }
    private func restyle() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        disc.backgroundColor = (hover && isEnabled ? NSTokens.hi : NSTokens.tube).cgColor
        disc.shadowColor = NSTokens.sign.withAlphaComponent(hover ? 0.9 : 0.5).cgColor
        disc.shadowRadius = hover ? 10 : 6
        CATransaction.commit()
        symbol.image = NSImage(systemSymbolName: playing ? "pause.fill" : "play.fill", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 13, weight: .bold))
        alphaValue = isEnabled ? 1 : 0.35
        let t = playing ? "Pause" : "Play"
        toolTip = "\(t)  (Space)"
        setAccessibilityLabel(t)
    }
    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        disc.frame = bounds
        CATransaction.commit()
        symbol.frame = bounds
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        guard isEnabled, bounds.contains(convert(e.locationInWindow, from: nil)) else { return }
        action()
    }
    override func accessibilityPerformPress() -> Bool { guard isEnabled else { return false }; action(); return true }
}

/// The scrubber (SummitUI Scrubber's look): 2 pt track, sign → tube gradient fill with a glow; on hover 4 pt with a
/// playhead; click / drag seeks on release.
@MainActor final class ShellScrubber: NSView {
    var onSeek: (Double) -> Void = { _ in }
    var progress: Double = 0 { didSet { if progress != oldValue, dragging == nil { redraw() } } }
    private let track = CALayer(), fill = CAGradientLayer(), head = CALayer()
    private var hover = false { didSet { if hover != oldValue { redraw() } } }
    private var dragging: Double?
    private var tracking: NSTrackingArea?
    override var isFlipped: Bool { true }
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.masksToBounds = false
        track.backgroundColor = NSColor(Tokens.tint(0.1)).cgColor
        fill.colors = [NSTokens.cobaltFill.cgColor, NSTokens.amethystText.cgColor]
        fill.startPoint = CGPoint(x: 0, y: 0.5); fill.endPoint = CGPoint(x: 1, y: 0.5)
        fill.shadowColor = NSTokens.cobaltText.withAlphaComponent(0.65).cgColor
        fill.shadowOpacity = 1
        fill.shadowOffset = .zero
        head.backgroundColor = NSTokens.hi.cgColor
        for l in [track, fill, head] { layer?.addSublayer(l) }
        setAccessibilityElement(true)
        setAccessibilityRole(.slider)
        setAccessibilityLabel("Position")
    }
    required init?(coder: NSCoder) { fatalError() }
    override func layout() { super.layout(); redraw() }
    private func redraw() {
        let p = CGFloat(dragging ?? progress), w = bounds.width, lit = hover || dragging != nil
        let h: CGFloat = lit ? 4 : 2, y = (bounds.height - h) / 2
        CATransaction.begin(); CATransaction.setDisableActions(true)
        track.frame = CGRect(x: 0, y: y, width: w, height: h)
        fill.frame = CGRect(x: 0, y: y, width: max(0, p * w), height: h)
        fill.shadowRadius = lit ? 6 : 3
        head.isHidden = !lit
        head.frame = CGRect(x: p * w - 1, y: (bounds.height - 10) / 2, width: 2, height: 10)
        CATransaction.commit()
        setAccessibilityValue(Double(p))
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
    override func acceptsFirstMouse(for e: NSEvent?) -> Bool { true }
    private func frac(_ e: NSEvent) -> Double { min(max(Double(convert(e.locationInWindow, from: nil).x / max(bounds.width, 1)), 0), 1) }
    override func mouseDown(with e: NSEvent) { dragging = frac(e); redraw() }
    override func mouseDragged(with e: NSEvent) { dragging = frac(e); redraw() }
    override func mouseUp(with e: NSEvent) {
        if let d = dragging { onSeek(d) }
        dragging = nil
        redraw()
    }
}

// MARK: - Perform / Lighting strip

/// Both decks: letter, play state, title + artist, time left (a live label on Perform's frame loop), and the note
/// that the normal player is paused.
@MainActor final class ShellPerformStripView: NSView {
    private let model: AppModel
    private let decks: [ShellStripDeck]
    private let lines = (1..<PerformModel.maxDecks).map { _ in NSView() }
    private let noteIcon = NSImageView()
    private let note = NSTextField(labelWithString: "")
    private var loop: ShellObservation?
    /// The decks named here: A and B; with more on screen, the ones that play (two at least).
    private(set) var shown = [0, 1]
    var active = false { didSet { if active != oldValue { activate() } } }
    private func activate() { for (d, v) in decks.enumerated() { v.active = active && shown.contains(d) } }
    override var isFlipped: Bool { true }
    static let height: CGFloat = 36
    static func choose(count: Int, playing: [Bool], loaded: [Bool]) -> [Int] {
        guard count > 2 else { return [0, 1] }
        let on = (0..<count).filter { playing[$0] }
        let rest = (0..<count).filter { !playing[$0] }
        return (on + (rest.filter { loaded[$0] } + rest.filter { !loaded[$0] }).prefix(max(2 - on.count, 0))).sorted()
    }

    init(model: AppModel) {
        self.model = model
        decks = (0..<PerformModel.maxDecks).map { ShellStripDeck(deck: $0, model: model) }
        super.init(frame: NSRect(x: 0, y: 0, width: 1300, height: Self.height))
        for l in lines { l.wantsLayer = true; l.layer?.backgroundColor = NSTokens.line.cgColor }
        noteIcon.image = NSImage(systemSymbolName: "pause.circle", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 11, weight: .regular))
        noteIcon.contentTintColor = NSTokens.faint
        noteIcon.imageScaling = .scaleNone
        note.font = Typo.nsBody(11)
        note.textColor = NSTokens.faint
        note.lineBreakMode = .byTruncatingTail
        toolTip = nil
        note.toolTip = PerfS.stripHelp
        noteIcon.toolTip = PerfS.stripHelp
        decks.forEach(addSubview)
        (lines + [noteIcon, note]).forEach(addSubview)
        for d in decks.dropFirst(2) { d.isHidden = true; d.active = false }
        let pm = PerformModel.shared
        loop = ShellObservation(read: { _ = pm.audioOn; _ = pm.deckCount; for d in 0..<PerformModel.maxDecks { _ = pm.decks[d].playing; _ = pm.trackIDs[d] } }, apply: { [weak self] in
            guard let self else { return }
            let now = Self.choose(count: pm.deckCount, playing: pm.decks.map(\.playing), loaded: pm.trackIDs.map { $0 != nil })
            let was = self.shown
            if now != was {
                self.shown = now
                for (d, v) in self.decks.enumerated() { v.isHidden = !now.contains(d) }
                self.activate()
            }
            let says = pm.audioOn ? PerfS.stripLive : PerfS.stripOff
            guard now != was || self.note.stringValue != says else { return }   // [r37] a deck switch often changes nothing here
            self.note.stringValue = says
            self.needsLayout = true
        })
    }
    required init?(coder: NSCoder) { fatalError() }

    override func layout() {
        super.layout()
        let W = bounds.width, H = bounds.height, pad = Tokens.s4
        let noteW = ceil(note.attributedStringValue.size().width) + 4
        // Decks: up to 420 each. The note shows whole while each deck keeps 200, else only its icon (the tooltip says it).
        let n = CGFloat(shown.count), gap = n > 3 ? Tokens.s2 : pad
        let avail = W - pad * 2 - (n - 1) * (gap * 2 + 1) - Tokens.s2
        let whole = (avail - noteW - 17) / n >= 200
        let dw = min(420, max(0, ((avail - (whole ? noteW + 17 : 17)) / n).rounded(.down)))
        note.isHidden = !whole
        let px = 1 / (window?.backingScaleFactor ?? 2)
        var x = pad
        for (i, l) in lines.enumerated() { l.isHidden = i >= shown.count - 1 }
        for (i, d) in shown.enumerated() {
            if i > 0 {
                lines[i - 1].frame = CGRect(x: x + gap, y: (H - 18) / 2, width: px, height: 18)
                x += gap + px + gap
            }
            decks[d].frame = CGRect(x: x, y: 0, width: dw, height: H)
            x += dw
        }
        let nw = whole ? noteW : 0
        note.frame = CGRect(x: W - pad - nw + 2, y: (H - 14) / 2 + 0.5, width: nw, height: 14)   // the cell's 2 pt inset
        noteIcon.frame = CGRect(x: note.frame.minX + 2 - 6 - 11, y: (H - 14) / 2 + 0.5, width: 11, height: 14)
    }
}

@MainActor final class ShellStripDeck: NSView {
    private let d: Int
    private let model: AppModel
    private let letter = NSTextField(labelWithString: "")
    private let state = NSImageView()
    private let title = NSTextField(labelWithString: "")
    private let time: PerformLiveLabel
    private var loop: ShellObservation?
    private var hover = false { didSet { if hover != oldValue { restyleHover() } } }
    private var downInside = false
    private var tracking: NSTrackingArea?
    var active = false { didSet { PerformModel.shared.setSink(time, suspended: !active) } }
    override var isFlipped: Bool { true }

    init(deck d: Int, model: AppModel) {
        self.d = d
        self.model = model
        time = PerformLiveLabel(font: .monospacedDigitSystemFont(ofSize: 11, weight: .medium), align: .right)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 4
        let pm = PerformModel.shared
        let color = NSColor(performDeckColor(d))
        letter.attributedStringValue = NSAttributedString(string: performDeckLetter(d), attributes: [
            .font: NSFont(name: "Michroma", size: 11) ?? .systemFont(ofSize: 11), .foregroundColor: color])
        letter.alignment = .center
        state.imageScaling = .scaleNone
        title.lineBreakMode = .byTruncatingTail
        title.cell?.truncatesLastVisibleLine = true
        time.model = pm
        time.toolTip = PerfS.remainingHelp
        time.provider = { m in
            let deck = m.decks[d]
            let left = (deck.duration - m.playhead[d]) / max(deck.rate, 0.01)
            let warn = deck.playing && left < 30
            return ("-" + PerformTimeText.short(deck.loaded ? left : 0), warn ? NSColor(Tokens.danger) : NSTokens.muted)
        }
        [letter, state, title, time].forEach(addSubview)
        let lib = model.library
        loop = ShellObservation(read: {
            _ = pm.trackIDs[d]; _ = pm.decks[d].playing; _ = pm.loadingIDs[d]; _ = lib.revision
        }, apply: { [weak self] in self?.update() })
    }
    required init?(coder: NSCoder) { fatalError() }

    private var hasTrack = false
    private func update() {
        let pm = PerformModel.shared
        let t = pm.trackIDs[d].flatMap { model.library.track(id: $0) }
        let playing = pm.decks[d].playing
        state.image = NSImage(systemSymbolName: playing ? "play.fill" : "pause.fill", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 8, weight: .bold))
        state.contentTintColor = playing ? NSColor(performDeckColor(d)) : NSTokens.faint
        state.isHidden = t == nil
        hasTrack = t != nil
        time.isHidden = t == nil
        let f = Typo.nsBody(12)
        if let t {
            let s = NSMutableAttributedString(string: t.title, attributes: [.font: f, .foregroundColor: NSTokens.hi])
            if !t.artist.isEmpty { s.append(NSAttributedString(string: "  " + t.artist, attributes: [.font: f, .foregroundColor: NSTokens.muted])) }
            title.attributedStringValue = s
        } else {
            title.attributedStringValue = NSAttributedString(string: pm.loadingIDs[d] != nil ? PerfS.loading : PerfS.emptyDeck,
                                                             attributes: [.font: f, .foregroundColor: NSTokens.faint])
        }
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let H = bounds.height, s2 = Tokens.s2
        var x: CGFloat = 0
        letter.frame = CGRect(x: x - 4, y: (H - 18) / 2 + 0.5, width: 20, height: 18); x += 12 + s2
        state.frame = CGRect(x: x, y: 0, width: 8, height: H); x += 8 + s2
        let tw = ceil(title.attributedStringValue.size().width) + 4
        let room = bounds.width - x - (hasTrack ? s2 + 46 : 0)
        let w = min(tw, max(0, room))
        title.frame = CGRect(x: x - 2, y: (H - 16) / 2, width: w, height: 16)
        time.frame = CGRect(x: x + w - 4 + s2, y: (H - 14) / 2, width: 46, height: 14)
    }

    private func restyleHover() {
        let clickable = model.router.screen != .perform
        layer?.backgroundColor = (hover && clickable) ? NSColor(Tokens.tint(0.06)).cgColor : nil
        toolTip = clickable ? L("perf.strip.openPerform", en: "Click to switch to Perform") : nil
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
    override func hitTest(_ p: NSPoint) -> NSView? { super.hitTest(p) == nil ? nil : self }
    override func acceptsFirstMouse(for e: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { downInside = true }
    override func mouseUp(with e: NSEvent) {
        defer { downInside = false }
        guard downInside, bounds.contains(convert(e.locationInWindow, from: nil)),
              model.router.screen != .perform else { return }
        model.router.go(.perform)
    }
    override func accessibilityPerformPress() -> Bool {
        guard model.router.screen != .perform else { return false }
        model.router.go(.perform)
        return true
    }
}
