import AppKit
import SummitKit
import SummitUI

@MainActor enum SetCheckS {
    static var button: String { L("setcheck.button", en: "Set check") }
    static var tip: String { L("setcheck.tip", en: "Tempo jumps and repeats in play order, and songs that bridge a jump") }
    static var clean: String { L("setcheck.clean", en: "Nothing stands out in play order.") }
    static var how: String { L("setcheck.how", en: "Click a line to show it in the playlist") }
    static var bridge: String { L("setcheck.bridge", en: "Bridge") }
    static var bridgeTip: String { L("setcheck.bridgeTip", en: "Songs that sound like both, at a tempo between them") }
    static var bridgeMenu: String { L("setcheck.bridgeMenu", en: "Bridge to Next Song…") }
    static var back: String { L("setcheck.back", en: "Set check") }
    static var none: String { L("setcheck.none", en: "No song in the library bridges these two.") }
    static var looking: String { L("setcheck.looking", en: "Looking…") }
    static var add: String { L("setcheck.add", en: "Put it between the two") }
    static var play: String { L("setcheck.play", en: "Listen") }
    static func number(_ x: Double) -> String { x == x.rounded() ? String(Int(x)) : String(format: "%.1f", x) }
    /// ": 85 counts as 170" when the second tempo is taken double or half; else nothing.
    static func counts(_ b: Int?, after a: Int?, _ lead: String) -> String {
        guard let b, let c = SetCheck.counted(b, after: a), c != Double(b) else { return "" }
        return lead + L("setcheck.counts", en: "{b} counts as {c}", ["b": b, "c": number(c)])
    }
    static var tempoToggle: String { L("setcheck.tempoToggle", en: "Tempo jumps") }
    static var artistToggle: String { L("setcheck.artistToggle", en: "Repeated artists") }
    static func over(_ n: Int) -> String { L("setcheck.over", en: "Over {n} %", ["n": n]) }
    static var overTip: String { L("setcheck.overTip", en: "How big a tempo step has to be to be listed") }
    static var off: String { L("setcheck.off", en: "Tempo jumps and repeated artists are switched off.") }
    static func follows() -> String { L("setcheck.follows", en: "This playlist follows rekordbox. Adding a song stops that; ⌘Z brings it back.") }
    static func text(_ i: SetCheck.Item, _ t: [Track]) -> String {
        switch i.note {
        case .tempo(let p):
            let pct = L("setcheck.percent", en: ", {p} %", ["p": String(format: "%+.0f", p).replacingOccurrences(of: "-", with: "−")])
            if PracticeMode.shared.enabled {
                return "\(PracticeMode.placeholder) → \(PracticeMode.placeholder) BPM" + pct
            }
            let a = t[i.row - 1].bpm, b = t[i.row].bpm
            return "\(a ?? 0) → \(b ?? 0) BPM\(counts(b, after: a, ": "))" + pct
        case .artist(let n, 1): return L("setcheck.artist1", en: "{x} twice in a row", ["x": n])
        case .run(let n, let k): return L("setcheck.artistRun", en: "{x} {n} times in a row", ["x": n, "n": k])
        case .artist(let n, let k): return L("setcheck.artistN", en: "{x} again after {n} songs", ["x": n, "n": k - 1 == 1 ? "1" : String(k - 1)]).replacingOccurrences(of: "after 1 songs", with: "after 1 song")
        case .song(let f): return L("setcheck.song", en: "Same song as row {n}", ["n": f + 1])
        }
    }
}

/// What Set check lists, remembered (FastPrefs).
@MainActor enum PLSetCheckPrefs {
    static var options: SetCheck.Options {
        get {
            SetCheck.Options(limit: LibPrefs.object("summit.pl.check.limit") as? Double ?? 8,
                             tempo: LibPrefs.object("summit.pl.check.tempo") as? Bool ?? true,
                             artists: LibPrefs.object("summit.pl.check.artists") as? Bool ?? true)
        }
        set {
            LibPrefs.set(newValue.limit, "summit.pl.check.limit")
            LibPrefs.set(newValue.tempo, "summit.pl.check.tempo")
            LibPrefs.set(newValue.artists, "summit.pl.check.artists")
        }
    }
}

/// [swlib] The Set check popover (native: closes on Esc and on a click outside). A plain list of lines; "Bridge" on a
/// tempo jump swaps the list for songs to put in between.
@MainActor final class PLSetCheckView: NSView {
    static let width: CGFloat = 460, rowH: CGFloat = 40, headH: CGFloat = 36, maxRows: CGFloat = 9
    let app: AppModel
    private let playlist: Int?
    private var tracks: [Track]
    /// Show these rows in the playlist.
    var reveal: ((Set<String>) -> Void)?
    var resized: ((NSSize) -> Void)?
    var close: (() -> Void)?
    private let title = PLText.label(SetCheckS.button, 10.5, color: NSTokens.sign, tracking: 1.6)
    private let note = PLText.body("", 11, color: NSTokens.muted)
    private let back = PLButton(icon: "chevron.left", size: 11)
    private let line = ShellLine()
    private let scroll = NSScrollView()
    private let list = PLFlippedView()
    private(set) var rows: [PLSetCheckRow] = []
    private(set) var items: [SetCheck.Item] = []
    /// The step a bridge is being looked for (its second song's row).
    private(set) var bridging: Int?
    private(set) var found: [SetCheck.Bridge] = []
    /// The choices row: tempo jumps on / off and their size, repeated artists on / off.
    let tempoToggle = PLButton(title: SetCheckS.tempoToggle, icon: nil, kind: .outline)
    let artistToggle = PLButton(title: SetCheckS.artistToggle, icon: nil, kind: .outline)
    let limits = LKSegmented<Int>()
    /// "Adding stops following rekordbox" (bridge view of a mirror).
    let warning = PLText.body(SetCheckS.follows(), 11, color: NSTokens.tube)
    private var choices: [NSView] { [tempoToggle, limits, artistToggle] }
    static let choiceH: CGFloat = 32
    private var task: Task<Void, Never>?
    private let practiceNotes = NoteObservers()
    /// Opened straight on one step (the track menu): there is no list to go back to.
    private let single: Bool

    /// `playlist`: the Summit playlist songs can be added to; nil = look only.
    init(app: AppModel, tracks: [Track], playlist: Int?, bridge row: Int? = nil) {
        self.app = app; self.tracks = tracks; self.playlist = playlist
        single = row != nil
        super.init(frame: NSRect(x: 0, y: 0, width: Self.width, height: 120))
        scroll.documentView = list
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        back.toolTip = SetCheckS.back; back.setAccessibilityLabel(SetCheckS.back)
        back.handler = { [weak self] in self?.showList() }
        for v in [title, note, back, line, scroll] as [NSView] { addSubview(v) }
        for b in choices { addSubview(b) }
        warning.isHidden = true
        addSubview(warning)
        tempoToggle.handler = { [weak self] in PLSetCheckPrefs.options.tempo.toggle(); self?.showList() }
        artistToggle.handler = { [weak self] in PLSetCheckPrefs.options.artists.toggle(); self?.showList() }
        limits.options = [8, 16].map { ($0, SetCheckS.over($0)) }
        limits.toolTip = SetCheckS.overTip
        limits.onSelect = { [weak self] n in
            var o = PLSetCheckPrefs.options
            o.limit = Double(n); o.tempo = true
            PLSetCheckPrefs.options = o
            self?.showList()
        }
        uiAnchor("pl.setCheck")
        practiceNotes.on(PracticeMode.changedNotification, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                if let row = self.bridging {
                    if self.tracks.indices.contains(row) { self.showFound(self.tracks[row]) }
                } else {
                    self.showList()
                }
            }
        }
        if let row { showBridge(row) } else { showList() }
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    deinit { task?.cancel() }

    override var acceptsFirstResponder: Bool { true }
    override func cancelOperation(_ sender: Any?) { close?() }
    override func keyDown(with e: NSEvent) { if e.keyCode == 53 { cancelOperation(nil) } else { super.keyDown(with: e) } }

    /// A rekordbox mirror that still follows, and that adding a song would stop.
    private var follows: Bool {
        guard let p = playlist.flatMap({ app.playlists.playlist($0) }) else { return false }
        return PlaylistLogic.mirror(of: p, rb: app.playlists.rbPlaylists)?.following == true
    }

    func showList() {
        task?.cancel()
        bridging = nil
        let o = PLSetCheckPrefs.options
        items = SetCheck.items(tracks, o)
        tempoToggle.active = o.tempo; artistToggle.active = o.artists
        for (b, on) in [(tempoToggle, o.tempo), (artistToggle, o.artists)] { b.setAccessibilityValue(on ? "on" : "off") }
        limits.selection = Int(o.limit)
        limits.alphaValue = o.tempo ? 1 : 0.45
        PLText.set(title, SetCheckS.button + (items.isEmpty ? "" : "  \(items.count)"), uppercase: true)
        note.stringValue = items.isEmpty ? (!o.tempo && !o.artists ? SetCheckS.off : SetCheckS.clean) : SetCheckS.how
        fill(items.map { i in
            let r = PLSetCheckRow(number: i.row + 1, title: SetCheckS.text(i, tracks), detail: line(for: i))
            var ids: Set<String> = [tracks[i.row].id]
            if case .run(_, let n) = i.note { ids = Set(tracks[i.row..<i.row + n].map(\.id)) }
            if case .tempo = i.note {
                ids.insert(tracks[i.row - 1].id)
                let b = PLButton(title: SetCheckS.bridge, icon: "arrow.left.and.right", kind: .outline)
                b.toolTip = SetCheckS.bridgeTip
                b.handler = { [weak self] in self?.showBridge(i.row) }
                r.buttons = [b]
            }
            r.click = { [weak self] in self?.reveal?(ids) }
            return r
        })
    }

    private func line(for i: SetCheck.Item) -> String {
        let t = tracks[i.row]
        if case .tempo = i.note { return tracks[i.row - 1].title + "  →  " + t.title }
        if case .run(_, let n) = i.note { return tracks[i.row..<i.row + n].map(\.title).joined(separator: ", ") }
        return t.title + " · " + t.artist
    }

    func showBridge(_ row: Int) {
        guard tracks.indices.contains(row), row > 0 else { return }
        bridging = row
        found = []
        let a = tracks[row - 1], b = tracks[row]
        PLText.set(title, a.title + "  →  " + b.title, uppercase: true)
        note.stringValue = SetCheckS.looking
        fill([])
        let lib = app.library, all = lib.tracks, limit = PLSetCheckPrefs.options.limit, have = Set(tracks.map(\.id)), space = lib.defaultSpace, api = app.api
        task?.cancel()
        task = Task { @MainActor [weak self] in
            let r: Result<[SetCheck.Bridge], Error>
            do {
                let x = Task { try await api.neighbors(of: a.index, k: 400, space: space) }   // [r32] not `async let`: the optimizer can break it ("freed pointer was not the last allocation")
                let y = Task { try await api.neighbors(of: b.index, k: 400, space: space) }   // [r32] not `async let`: the optimizer can break it ("freed pointer was not the last allocation")
                let (na, nb) = try await (x.value, y.value)
                r = .success(await Task.detached(priority: .userInitiated) {
                    SetCheck.bridges(from: a, to: b, nearA: na, nearB: nb, tracks: all, exclude: have, tempo: limit)
                }.value)
            } catch { r = .failure(error) }
            guard let self, !Task.isCancelled, self.bridging == row else { return }
            switch r {
            case .success(let t): self.found = t; self.showFound(b)
            case .failure(let e): self.note.stringValue = e.summitMessage
            }
        }
    }

    private func showFound(_ next: Track) {
        guard let row = bridging else { return }
        let practice = PracticeMode.shared.enabled
        let a = tracks[row - 1]
        let to = SetCheck.counted(next.bpm, after: a.bpm).map(SetCheckS.number) ?? "–"
        note.stringValue = found.isEmpty ? SetCheckS.none
            : (practice ? "\(PracticeMode.placeholder) → \(PracticeMode.placeholder) BPM"
                        : "\(a.bpm ?? 0) → \(to) BPM" + SetCheckS.counts(next.bpm, after: a.bpm, ", ")) + " · " + SetCheckS.bridgeTip
        fill(found.map { f in
            // Tempos as they count between the two songs; the song's own tempo when that differs.
            let t = f.track
            let own = practice ? "" : (t.bpm.map { Double($0) == f.bpm ? "" : " · " + L("setcheck.counts", en: "{b} counts as {c}", ["b": $0, "c": SetCheckS.number(f.bpm)]) } ?? "")
            let bpmText = practice ? PracticeMode.placeholder : SetCheckS.number(f.bpm)
            let r = PLSetCheckRow(number: nil, title: t.title, detail: t.artist + own, value: bpmText + "  " + (t.key ?? ""))
            let play = PLButton(icon: "play.fill", size: 10)
            play.toolTip = SetCheckS.play; play.setAccessibilityLabel(SetCheckS.play + ": " + t.title)
            play.handler = { [weak self] in self?.app.player.play(id: t.id) }
            r.buttons = [play]
            if playlist != nil {
                let add = PLButton(icon: "plus", size: 11)
                add.toolTip = SetCheckS.add + (follows ? "\n" + SetCheckS.follows() : ""); add.setAccessibilityLabel(SetCheckS.add + ": " + t.title)
                add.handler = { [weak self] in self?.add(t, before: next) }
                r.buttons.append(add)
            }
            return r
        })
    }

    /// Put a bridge song in front of `next` (one undo step, with the usual toast), then back to the list.
    func add(_ t: Track, before next: Track) {
        guard let playlist, let p = app.playlists.playlist(playlist) else { return }
        app.playlists.add([t.id], to: playlist, at: p.ids.firstIndex(of: next.id))
        guard let now = app.playlists.playlist(playlist) else { return }
        tracks = app.library.tracks(ids: now.ids)
        reveal?([t.id])
        if single { close?() } else { showList() }
    }

    private var extra: CGFloat = 0
    private func fill(_ r: [PLSetCheckRow]) {
        rows.forEach { $0.removeFromSuperview() }
        rows = r
        rows.forEach { list.addSubview($0) }
        back.isHidden = bridging == nil || single
        let listing = bridging == nil
        choices.forEach { $0.isHidden = !listing }
        warning.isHidden = listing || rows.isEmpty || !follows
        extra = listing ? Self.choiceH : warning.isHidden ? 0 : 20
        let h = Self.headH + 22 + extra + min(CGFloat(rows.count), Self.maxRows) * Self.rowH + (rows.isEmpty ? 4 : 0)
        setFrameSize(NSSize(width: Self.width, height: h))
        resized?(frame.size)
        needsLayout = true
        scroll.contentView.scroll(to: .zero)
    }

    override func layout() {
        super.layout()
        let w = bounds.width
        let x: CGFloat = back.isHidden ? 16 : 40
        back.frame = NSRect(x: 8, y: 6, width: 27, height: 25)
        title.frame = NSRect(x: x, y: 10, width: w - x - 16, height: FastLabel.lineHeight(title.font!))
        note.frame = NSRect(x: 14, y: 32, width: w - 28, height: FastLabel.lineHeight(note.font!))
        var cx: CGFloat = 14
        for b in choices {
            let s = b === limits ? NSSize(width: limits.width, height: limits.height) : b.intrinsicContentSize
            b.frame = NSRect(x: cx, y: Self.headH + 19, width: s.width, height: s.height)
            cx += s.width + (b === limits ? 20 : 6)
        }
        warning.frame = NSRect(x: 14, y: Self.headH + 16, width: w - 28, height: FastLabel.lineHeight(warning.font!))
        let top = Self.headH + 21 + extra
        line.frame = NSRect(x: 0, y: top, width: w, height: 1 / (window?.backingScaleFactor ?? 2))
        line.isHidden = rows.isEmpty
        scroll.frame = NSRect(x: 0, y: top + 1, width: w, height: max(0, bounds.height - top - 1))
        list.frame = NSRect(x: 0, y: 0, width: w, height: CGFloat(rows.count) * Self.rowH)
        for (i, r) in rows.enumerated() { r.frame = NSRect(x: 0, y: CGFloat(i) * Self.rowH, width: w, height: Self.rowH) }
    }
}

/// One line: row number, what, where; buttons on the right; a hairline below.
@MainActor final class PLSetCheckRow: NSView {
    private let number = PLText.mono()
    let title: NSTextField
    let detail: NSTextField
    private let value = PLText.mono()
    private let line = ShellLine(color: NSTokens.lineSoft)
    var buttons: [PLButton] = [] { didSet { oldValue.forEach { $0.removeFromSuperview() }; buttons.forEach(addSubview); needsLayout = true } }
    var click: (() -> Void)? { didSet { setAccessibilityRole(click == nil ? .group : .button) } }
    private var tracking: NSTrackingArea?

    init(number n: Int?, title t: String, detail d: String, value v: String = "") {
        title = PLText.body(t, 12, color: NSTokens.text, weight: .medium)
        detail = PLText.body(d, 11, color: NSTokens.muted)
        super.init(frame: .zero)
        wantsLayer = true
        number.stringValue = n.map(String.init) ?? ""
        number.alignment = .right
        value.stringValue = v
        value.alignment = .right
        for x in [number, title, detail, value, line] as [NSView] { addSubview(x) }
        toolTip = t + "\n" + d
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(t + ", " + d)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override func accessibilityPerformPress() -> Bool { click?(); return click != nil }
    override func mouseUp(with e: NSEvent) { if bounds.contains(convert(e.locationInWindow, from: nil)) { click?() } }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { layer?.backgroundColor = NSTokens.hover.cgColor }
    override func mouseExited(with e: NSEvent) { layer?.backgroundColor = nil }

    override func layout() {
        super.layout()
        let w = bounds.width, h = bounds.height
        var right = w - 12
        for b in buttons.reversed() {
            let s = b.intrinsicContentSize
            b.frame = NSRect(x: right - s.width, y: (h - s.height) / 2, width: s.width, height: s.height)
            right = b.frame.minX - 4
        }
        if !value.stringValue.isEmpty {
            value.frame = NSRect(x: right - 76, y: (h - 15) / 2, width: 72, height: 15)
            right = value.frame.minX
        }
        let x: CGFloat = number.stringValue.isEmpty ? 14 : 50
        number.frame = NSRect(x: 8, y: 6, width: 34, height: 15)
        title.frame = NSRect(x: x, y: 5, width: max(0, right - x - 8), height: FastLabel.lineHeight(title.font!))
        detail.frame = NSRect(x: x, y: 21, width: max(0, right - x - 8), height: FastLabel.lineHeight(detail.font!))
        line.frame = NSRect(x: 14, y: h - 0.5, width: w - 14, height: 0.5)
    }
}

extension PLDetailView {
    /// The Set check popover on its button; `bridge`: straight to the songs between this row and the one before.
    func openSetCheck(bridge row: Int? = nil) {
        if let p = setCheckPopover, p.isShown { p.close(); if row == nil { return } }
        guard let anchor = actionButtons.first(where: { $0.title == SetCheckS.button }), shown != nil else { return }
        let v = PLSetCheckView(app: app, tracks: tracks, playlist: shown?.editable == true ? shown?.summit?.id : nil, bridge: row)
        v.reveal = { [weak self] ids in self?.revealRows(ids) }
        let p = NSPopover()
        p.behavior = .transient
        p.animates = false
        p.appearance = NSAppearance(named: .darkAqua)
        let c = NSViewController()
        c.view = v
        p.contentViewController = c
        p.contentSize = v.frame.size
        v.resized = { [weak p] s in p?.contentSize = s }
        v.close = { [weak p] in p?.close() }
        p.show(relativeTo: anchor.bounds, of: anchor, preferredEdge: .maxY)
        v.window?.makeFirstResponder(v)   // Esc closes it
        setCheckPopover = p
    }

    /// Select these rows and scroll to the first, in play order.
    func revealRows(_ ids: Set<String>) {
        if sort != nil { sort = nil }
        setSelection(ids)
        updateTable()
        guard let t = tableBox, let k = t.displayedTracks.firstIndex(where: { ids.contains($0.id) }) else { return }
        t.tableView.scrollRowToVisible(min(k + 6, t.displayedTracks.count - 1))
        t.tableView.scrollRowToVisible(k)
    }
}
