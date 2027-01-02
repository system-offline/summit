import AppKit
import PerformEngine
import SummitKit
import SummitUI

/// [akdecks] The Pro DJ Link tab (`CtlLinkView` in AppKit): listen or simulate, the devices and players heard, which
/// deck the lighting follows per player, and matching a player's track to the library. Labels are updated in place
/// (10 reads a second while listening); the layout moves only when something appears, goes or changes size.
@MainActor final class CKLinkView: CKDocView {
    weak var app: AppModel?
    var model: CtlModel { CtlModel.shared }
    private let help = CKWrap(CtlS.linkHelp, font: PKFont.body(12), color: PKColor.muted)
    private let led = PKLEDView()
    private let modeText = PKLabel("", font: PKFont.body(12, .medium), color: PKColor.text)
    private let stop = PKFlatButton(CtlS.stop, icon: "stop.fill", kind: .outline) { CtlModel.shared.stopLink() }
    private let listen = PKFlatButton(CtlS.listen, icon: "antenna.radiowaves.left.and.right", kind: .primary) { CtlModel.shared.startLink(simulate: false) }
    private let simulate = PKFlatButton(CtlS.simulate, icon: "testtube.2", kind: .outline) { CtlModel.shared.startLink(simulate: true) }
    private let off = PKLabel(CtlS.linkOff, font: PKFont.body(11), color: PKColor.faint)
    private let encryption = CKWrap(CtlS.encryption, font: PKFont.body(10.5), color: PKColor.faint)
    private let hair1 = PKHairline(PKColor.lineSoft)
    private let counters = CKWrap("", font: CK.mono(10.5), color: PKColor.faint, selectable: true)
    private var errors: [CKWrap] = []
    private let devTitle = CK.caps(CtlS.devicesOnLink, 9.5)
    private let noPlayers = CKWrap(CtlS.noPlayers, font: PKFont.body(11), color: PKColor.faint)
    private var devices: [CKLinkDeviceRow] = []
    private let hair2 = PKHairline(PKColor.lineSoft)
    private let playersTitle = CK.caps(CtlS.players, 9.5)
    private var players: [CKLinkPlayerRow] = []
    private var running = false
    private var lastWidth: CGFloat = 0
    private var minH: CGFloat = 0
    private var sig = ""

    init(app: AppModel?) {
        self.app = app
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        [help, led, modeText, stop, listen, simulate, off, encryption, hair1, counters, devTitle, noPlayers, hair2, playersTitle].forEach(addSubview)
        listen.uiAnchor("ctl.link.listen")
        refresh()
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Reads the link state (observation scope) and updates the labels; lays out again only when the shape changed.
    func refresh() {
        let l = model.link
        let matches = model.linkMatch
        running = l?.running == true
        led.set(on: true, busy: false)
        modeText.set(l?.simulated == true ? CtlS.simulate : CtlS.listen)
        for v in [led, modeText, stop] as [NSView] { show(v, running) }
        for v in [listen, simulate, off] as [NSView] { show(v, !running) }
        let on = running
        for v in [hair1, counters, devTitle, hair2, playersTitle] as [NSView] { show(v, on) }
        var shape = "\(on)"
        if let l, on {
            let c = l.counters
            counters.set("\(CtlS.packets): \(c?.packets ?? 0) · keep-alive \(c?.keepAlive ?? 0) · beat \(c?.beat ?? 0) · position \(c?.position ?? 0) · status \(c?.status ?? 0) · on-air \(c?.onAir ?? 0) · unreadable \(c?.short ?? 0)")
            let errs = l.errors ?? []
            while errors.count < errs.count { let e = CKWrap("", font: PKFont.body(11), color: PKColor.danger); errors.append(e); addSubview(e) }
            for (i, e) in errors.enumerated() { show(e, i < errs.count); if i < errs.count { e.set(errs[i]) } }
            show(noPlayers, l.devices.isEmpty)
            while devices.count < l.devices.count { let d = CKLinkDeviceRow(); devices.append(d); addSubview(d) }
            for (i, d) in devices.enumerated() { show(d, i < l.devices.count); if i < l.devices.count { d.set(l.devices[i]) } }
            while players.count < l.players.count { let p = CKLinkPlayerRow(); players.append(p); addSubview(p) }
            let lib = app?.library.tracks ?? []
            for (i, p) in players.enumerated() {
                show(p, i < l.players.count)
                if i < l.players.count { p.set(l.players[i], match: matches[l.players[i].number], library: lib) }
            }
            shape += "|\(errs)|\(l.devices.count)|\(players.prefix(l.players.count).map { $0.hasMatch ? "m" : "-" }.joined())|\(counters.stringValue.count)"
        } else {
            show(noPlayers, false)
            errors.forEach { show($0, false) }
            devices.forEach { show($0, false) }
            players.forEach { show($0, false) }
        }
        if shape != sig { sig = shape; relayout() }
    }

    func fit(width: CGFloat, minHeight: CGFloat) {
        minH = minHeight
        if width != lastWidth || frame.height < minHeight { lastWidth = width; relayout() }
    }

    /// VStack(spacing 12), padding 16, at most 900 wide (padding included).
    func relayout() {
        let w = lastWidth
        guard w > 0 else { return }
        let pad = Tokens.s4, cw = min(900, w) - 2 * pad
        var s = CKStack(y: pad, spacing: Tokens.s3)
        help.put(x: pad, y: s.next(help.height(for: cw)), width: cw)
        let ry = s.next(22), mid = ry + 11
        if running {
            place(led, CGRect(x: pad, y: mid - 3.5, width: 7, height: 7))
            let b = modeText.put(x: pad + 7 + 8, midY: mid)
            place(stop, CGRect(x: b.maxX + 8, y: ry, width: stop.idealWidth, height: 22))
        } else {
            place(listen, CGRect(x: pad, y: ry, width: listen.idealWidth, height: 22))
            place(simulate, CGRect(x: listen.frame.maxX + 8, y: ry, width: simulate.idealWidth, height: 22))
            off.put(x: simulate.frame.maxX + 8, midY: mid, maxWidth: pad + cw - simulate.frame.maxX - 8)
        }
        encryption.put(x: pad, y: s.next(encryption.height(for: cw)), width: cw)
        if running {
            let px = PKHairline.px(self)
            place(hair1, CGRect(x: pad, y: s.next(px), width: cw, height: px))
            counters.put(x: pad, y: s.next(counters.height(for: cw)), width: cw)
            for e in errors where !e.isHidden { e.put(x: pad, y: s.next(e.height(for: cw)), width: cw) }
            devTitle.put(x: pad, y: s.next(devTitle.ideal.height))
            if !noPlayers.isHidden { noPlayers.put(x: pad, y: s.next(noPlayers.height(for: cw)), width: cw) }
            for d in devices where !d.isHidden { place(d, CGRect(x: pad, y: s.next(CKLinkDeviceRow.height), width: cw, height: CKLinkDeviceRow.height)) }
            place(hair2, CGRect(x: pad, y: s.next(px), width: cw, height: px))
            playersTitle.put(x: pad, y: s.next(playersTitle.ideal.height))
            for p in players where !p.isHidden { let h = p.height; place(p, CGRect(x: pad, y: s.next(h), width: cw, height: h)) }
        }
        let h = max(minH, s.bottom + pad)
        if frame.size != CGSize(width: w, height: h) { setFrameSize(CGSize(width: w, height: h)) }
    }
}

/// A device heard on the link: number, name, kind, IP.
@MainActor final class CKLinkDeviceRow: PKView {
    static let height = PKFont.lineHeight(PKFont.body(12))
    private let num = PKLabel("", font: CK.mono(11), color: PKColor.tube)
    private let name = CK.text("", PKFont.body(12), PKColor.text)
    private let kind = CK.text("", PKFont.body(11), PKColor.muted)
    private let ip = PKLabel("", font: CK.mono(10.5), color: PKColor.faint)
    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .never
        [num, name, kind, ip].forEach(addSubview)
    }
    required init?(coder: NSCoder) { fatalError() }
    func set(_ d: ProLinkDevice) {
        num.set("\(d.number)"); name.set(d.name); kind.set(d.kind); ip.set(d.ip)
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let mid = bounds.height / 2
        num.put(x: 0, midY: mid, maxWidth: 26)
        name.put(x: 36, midY: mid, maxWidth: 160)
        kind.put(x: 206, midY: mid, maxWidth: 70)
        ip.put(x: 286, midY: mid)
    }
}

/// A player: number, name + state, BPM, pitch, beat dots, position; lighting deck menu, Find in library; the match.
@MainActor final class CKLinkPlayerRow: PKView {
    private let num = PKLabel("", font: CK.mono(16), color: PKColor.tube)
    private let name = CK.text("", PKFont.body(12.5, .medium), PKColor.text)
    private let state = CK.text("", PKFont.body(10.5), PKColor.faint)
    private let bpm = PKLabel("", font: CK.mono(12), color: PKColor.text)
    private let pitch = PKLabel("", font: CK.mono(11), color: PKColor.muted)
    private let dots = CKBeatDots()
    private let pos = PKLabel("", font: CK.mono(11), color: PKColor.muted)
    private let follow = CKMenuButton()
    private let find: PKFlatButton
    private let best = CK.text("", PKFont.body(11, .medium), PKColor.text)
    private let why = CK.text("", PKFont.body(10.5), PKColor.faint)
    private let note = CK.text("", PKFont.body(10.5), PKColor.muted)
    private var player: ProLinkPlayer?
    private var library: [Track] = []
    private(set) var hasMatch = false

    override init(frame: NSRect) {
        find = PKFlatButton(CtlS.match, kind: .outline) { }
        super.init(frame: frame)
        layerContentsRedrawPolicy = .never
        find.action = { [weak self] in
            guard let self, let p = self.player else { return }
            CtlModel.shared.match(player: p, library: self.library)
        }
        follow.items = { [weak self] in
            guard let p = self?.player else { return [] }
            return [(CtlS.auto, { CtlModel.shared.assignAuto(p) })]
                + (0..<4).map { d in (performDeckLetter(d), { CtlModel.shared.assign(deck: d, player: p.number) }) }
        }
        [num, name, state, bpm, pitch, dots, pos, follow, find, best, why, note].forEach(addSubview)
    }
    required init?(coder: NSCoder) { fatalError() }

    private func mmss(_ s: Double) -> String { String(format: "%d:%02d", Int(s) / 60, Int(s) % 60) }

    func set(_ p: ProLinkPlayer, match m: ProLinkMatchResult?, library lib: [Track]) {
        player = p; library = lib
        num.set("\(p.number)")
        name.set(p.name)
        state.set([p.playing ? CtlS.playing : CtlS.stopped, p.onAir.map { $0 ? CtlS.onAir : CtlS.offAir }].compactMap { $0 }.joined(separator: " · ") + " (\(p.playingSource))",
                  color: p.playing ? PKColor.green : PKColor.faint)
        bpm.set(String(format: "%.2f BPM", p.bpm))
        pitch.set(String(format: "%+.2f%%", (p.pitch - 1) * 100))
        dots.set(beat: p.beatInBar, playing: p.playing)
        show(pos, p.position != nil)
        if let s = p.position { pos.set(mmss(s) + (p.trackLength.map { " / " + mmss($0) } ?? "")) }
        follow.title = "\(CtlS.lightingDecks): \(p.summitDeck.map(performDeckLetter) ?? "—")"
        hasMatch = m != nil
        if let m {
            let b = m.best.flatMap { b in lib.first { $0.id == b.id } }
            show(best, b != nil)
            if let b { best.set("\(b.artist) — \(b.title)", color: m.confident ? PKColor.green : PKColor.text) }
            show(why, m.best != nil); why.set(m.best?.why.joined(separator: ", ") ?? "")
            show(note, m.note != nil); note.set(m.note ?? "")
        } else {
            [best, why, note].forEach { show($0, false) }
        }
        needsLayout = true
    }

    private static let topH: CGFloat = max(PKFont.lineHeight(PKFont.body(12.5, .medium)) + 1 + PKFont.lineHeight(PKFont.body(10.5)), 22)
    private static let matchH: CGFloat = PKFont.lineHeight(PKFont.body(11, .medium))
    var height: CGFloat { 4 + Self.topH + (hasMatch ? 4 + Self.matchH : 0) + 4 }

    override func layout() {
        super.layout()
        let w = bounds.width, top: CGFloat = 4, mid = top + Self.topH / 2
        num.put(x: 0, midY: mid, maxWidth: 26)
        let nh = name.ideal.height + 1 + state.ideal.height
        name.put(x: 38, y: mid - nh / 2, maxWidth: 170)
        state.put(x: 38, y: mid - nh / 2 + name.ideal.height + 1, maxWidth: 170)
        bpm.put(x: 220, midY: mid, maxWidth: 90)
        pitch.put(x: 322, midY: mid, maxWidth: 64)
        place(dots, CGRect(x: 398, y: mid - 3.5, width: CKBeatDots.width, height: 7))
        if !pos.isHidden { pos.put(x: 398 + CKBeatDots.width + 12, midY: mid) }
        place(find, CGRect(x: w - find.idealWidth, y: mid - 11, width: find.idealWidth, height: 22))
        let mw = follow.idealWidth
        place(follow, CGRect(x: find.frame.minX - 12 - mw, y: mid - 9, width: mw, height: 18))
        if hasMatch {
            let mm = top + Self.topH + 4 + Self.matchH / 2
            var x: CGFloat = 38
            for l in [best, why, note] where !l.isHidden { x = l.put(x: x, midY: mm, maxWidth: w - x).maxX + 6 }
        }
    }
}

/// Four beat dots (7 pt, 3 apart): the current beat sign-blue while playing.
@MainActor final class CKBeatDots: PKView {
    static let width: CGFloat = 4 * 7 + 3 * 3
    private var beat = 0, playing = false
    override init(frame: NSRect) {
        super.init(frame: frame)
        keepsContents = true
    }
    required init?(coder: NSCoder) { fatalError() }
    func set(beat b: Int, playing p: Bool) { if b != beat || p != playing { beat = b; playing = p; needsDisplay = true } }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func draw(_ r: NSRect) {
        for i in 1...4 {
            (i == beat && playing ? PKColor.sign : PKColor.faint.withAlphaComponent(0.4)).setFill()
            NSBezierPath(ovalIn: CGRect(x: CGFloat(i - 1) * 10, y: 0, width: 7, height: 7)).fill()
        }
    }
}

/// `Menu { … }.menuStyle(.borderlessButton)`: accent-coloured title and chevron; click shows the menu below it.
@MainActor final class CKMenuButton: PKView {
    var title = "" { didSet { if title != oldValue { needsDisplay = true; setAccessibilityTitle(title) } } }
    var items: () -> [(String, () -> Void)] = { [] }
    private static let font = PKFont.body(11)
    override init(frame: NSRect) {
        super.init(frame: frame); keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.menuButton)
    }
    required init?(coder: NSCoder) { fatalError() }
    /// The borderless menu label: title, 2 pt, a 7 pt chevron, 6 pt trailing.
    var idealWidth: CGFloat { PKFont.width(title, Self.font) + 2 + 7 + 6 }
    override func draw(_ r: NSRect) {
        let c = NSColor.controlAccentColor
        PKDraw.text(title, Self.font, color: c, x: 0, midY: bounds.midY)
        PKDraw.symbol("chevron.down", 7, .semibold, color: c, center: CGPoint(x: PKFont.width(title, Self.font) + 2 + 3.5, y: bounds.midY + 0.5))
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { popUp() }
    override func accessibilityPerformPress() -> Bool { popUp(); return true }
    override func accessibilityPerformShowMenu() -> Bool { popUp(); return true }
    private func popUp() {
        let m = NSMenu()
        for (t, f) in items() {
            let i = NSMenuItem(title: t, action: #selector(CKMenuTarget.fire(_:)), keyEquivalent: "")
            let target = CKMenuTarget(f)
            i.target = target
            i.representedObject = target
            m.addItem(i)
        }
        m.popUp(positioning: nil, at: CGPoint(x: 0, y: bounds.maxY + 2), in: self)
    }
}

@MainActor final class CKMenuTarget: NSObject {
    let f: () -> Void
    init(_ f: @escaping () -> Void) { self.f = f }
    @objc func fire(_ sender: Any?) { f() }
}
