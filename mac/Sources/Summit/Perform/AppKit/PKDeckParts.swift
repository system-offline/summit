import AppKit
import PerformEngine
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [akdecks] Smaller deck-header and deck-row parts in AppKit: cover art, the fidelity dot, the "Pairs with" badge and
// the stems row.

/// Cover art (ArtView): a raised square with a music note until the art is decoded off main.
@MainActor final class PKArtView: PKView {
    weak var cache: ArtCache?
    private(set) var id: String?
    private var image: CGImage?
    private var task: Task<Void, Never>?
    let size: CGFloat

    init(size: CGFloat) {
        self.size = size
        super.init(frame: CGRect(x: 0, y: 0, width: size, height: size))
        layer?.masksToBounds = true
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(id: String?) {
        guard id != self.id else { return }
        self.id = id
        image = nil
        task?.cancel()
        needsDisplay = true
        guard let id, let cache else { return }
        let px = Int(size * (window?.backingScaleFactor ?? 2))
        if let hit = cache.cached(id, pixels: px) { image = hit; return }
        task = Task { [weak self] in
            let img = await cache.image(id, pixels: px)
            guard !Task.isCancelled, let self, self.id == id else { return }
            self.image = img
            self.needsDisplay = true
        }
    }

    override func draw(_ r: NSRect) {
        PKColor.raised.setFill(); bounds.fill()
        if let image, let ctx = NSGraphicsContext.current?.cgContext {
            // aspect fill
            let iw = CGFloat(image.width), ih = CGFloat(image.height)
            let s = max(bounds.width / iw, bounds.height / ih)
            let w = iw * s, h = ih * s
            ctx.saveGState()
            ctx.translateBy(x: 0, y: bounds.height)
            ctx.scaleBy(x: 1, y: -1)
            ctx.interpolationQuality = .high
            ctx.draw(image, in: CGRect(x: (bounds.width - w) / 2, y: (bounds.height - h) / 2, width: w, height: h))
            ctx.restoreGState()
        } else {
            PKDraw.symbol("music.note", size * 0.32, .light, color: PKColor.faint, center: CGPoint(x: bounds.midX, y: bounds.midY))
        }
    }
}

/// The fidelity dot on a deck header (FidelityDeckDot): click → the "why" popover.
@MainActor final class PKFidelityDot: PKView {
    let d: Int
    let state: PKScreenState
    private var level = "info" { didSet { if level != oldValue { needsDisplay = true } } }
    private var analysing = false { didSet { if analysing != oldValue { needsDisplay = true } } }
    private var obs: PKObservation?
    private weak var popover: NSPopover?

    init(d: Int, state: PKScreenState) {
        self.d = d; self.state = state
        super.init(frame: CGRect(x: 0, y: 0, width: 16, height: 22))
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        uiAnchor("perf.fidelity.\(d)")
    }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, obs == nil {
            FidelityModel.shared.start()
            obs = PKObservation { [weak self] in self?.refresh() }
        }
    }

    private func refresh() {
        let fid = FidelityModel.shared
        let deck = fid.deck(d)
        level = deck?.loaded == true ? deck?.level ?? "info" : "info"
        analysing = fid.analysing.indices.contains(d) ? fid.analysing[d] : false
        let top = deck?.items.first.map { FidS.line($0, source: deck?.source).title }
        let tip = FidS.dotHelp(level, top)
        if toolTip != tip { toolTip = tip; setAccessibilityHelp(tip) }
        setAccessibilityLabel(FidS.title + " " + level)
    }

    override func draw(_ r: NSRect) {
        let c = NSColor(FidColor.of(level)).withAlphaComponent(level == "info" ? 0.45 : 1)
        c.setFill()
        NSBezierPath(ovalIn: CGRect(x: bounds.midX - 3.5, y: bounds.midY - 3.5, width: 7, height: 7)).fill()
        if analysing {
            PKColor.muted.withAlphaComponent(0.6).setStroke()
            let p = NSBezierPath(ovalIn: CGRect(x: bounds.midX - 5.5, y: bounds.midY - 5.5, width: 11, height: 11)); p.lineWidth = 1; p.stroke()
        }
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) { if bounds.contains(convert(e.locationInWindow, from: nil)) { toggle() } }
    override func accessibilityPerformPress() -> Bool { toggle(); return true }
    private func toggle() {
        if let p = popover, p.isShown { p.close(); return }
        popover = PKPopover.show(FidelityDeckPopover(d: d), state: state, from: self, below: true, width: 440)
    }
}

/// "⇄ Pairs with A" under a deck's title when the track on another deck pairs into this one (PairDeckBadge).
@MainActor final class PKPairBadge: PKView {
    let d: Int
    weak var model: PerformModel?
    private let label = PKLabel("", font: PKFont.body(10.5, .medium), color: PKColor.cyan)
    private(set) var other: Int?

    init(d: Int, model: PerformModel) {
        self.d = d; self.model = model
        super.init(frame: .zero)
        addSubview(label)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Reads (tracked) whether the badge shows and what it says; call from the deck's refresh.
    func refresh(app: AppModel?) {
        guard let m = model, let app else { other = nil; return }
        _ = app.pairs.revision
        var match: (Int, TrackPair)?
        if let me = m.trackIDs[d] {
            for o in 0..<m.deckCount where o != d {
                if let id = m.trackIDs[o], let p = app.pairs.pair(from: id, to: me) { match = (o, p); break }
            }
        }
        other = match?.0
        guard let (o, p) = match else { return }
        label.set(PairS.withDeck(o))
        let tip = [PairS.withDeck(o), p.note, PairS.cueName(p.exit_cue).map { "\(PairS.exitAt): \($0)" },
                   PairS.cueName(p.entry_cue).map { "\(PairS.entryAt): \($0)" }, PairS.why(p)].compactMap { $0 }.joined(separator: "\n")
        toolTip = tip
        setAccessibilityLabel(PairS.withDeck(o))
        setAccessibilityHelp(tip)
        needsDisplay = true
        needsLayout = true
    }

    var idealWidth: CGFloat { other == nil ? 0 : iconW + 3 + label.ideal.width }
    private var iconW: CGFloat { PKFont.symbol("link", 9)?.size.width ?? 10 }

    override func layout() {
        super.layout()
        let t = label.ideal
        label.place(in: CGRect(x: iconW + 3, y: ((bounds.height - t.height) / 2).rounded(), width: t.width, height: t.height))
    }
    override func draw(_ r: NSRect) {
        PKDraw.symbol("link", 9, .semibold, color: PKColor.cyan, center: CGPoint(x: iconW / 2, y: bounds.midY))
    }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) { if let id = model?.trackIDs[d] { PairsUI.shared.open(id) } }
    override func accessibilityPerformPress() -> Bool { if let id = model?.trackIDs[d] { PairsUI.shared.open(id) }; return true }
}

/// A deck's stems row (PerformStemPads): four pads when ready; otherwise what's happening and how to get there.
@MainActor final class PKStemsRow: PKView {
    let d: Int
    weak var model: PerformModel?
    let state: PKScreenState
    var emptyReason: String? { didSet { if emptyReason != oldValue { refresh() } } }
    private let title = PKLabel(StemS.title, font: PKFont.label(9), color: PKColor.faint, kern: 1.2)
    private let rail = PKRail()
    private var pads: [PKKey] = []
    private let all = PKKey()
    private let info: PKIconButton
    private let text = PKLabel("", font: PKFont.body(10.5), color: PKColor.faint)
    private let hint = PKLabel("", font: PKFont.body(10.5), color: PKColor.faint)
    private let button = PKKey()
    private let progress = NSProgressIndicator()
    private var obs: PKObservation?
    private weak var popover: NSPopover?
    private var mode = 0   // 0 pads, 1 text only, 2 progress + text, 3 text + button, 4 button + hint
    static let colors: [NSColor] = PerformStemPads.colors.map { NSColor($0) }

    init(d: Int, model: PerformModel, state: PKScreenState) {
        self.d = d; self.model = model; self.state = state
        weak var me: PKStemsRow?
        info = PKIconButton("info.circle", size: 11, help: StemS.infoHelp) { me?.toggleInfo() }
        super.init(frame: .zero)
        me = self
        for k in StemKind.allCases {
            let p = PKKey(PKKey.Face(title: StemS.name(k), color: Self.colors[k.rawValue], height: 22), help: StemS.padHelp(k))
            p.action = { [weak self] in guard let self else { return }; PerformStemsModel.shared.toggle(self.d, k) }
            p.onRefuse = { [weak self] r in guard let self else { return }; self.model?.refuse(self.d, r) }
            p.menu = Self.padMenu(d, k)
            pads.append(p)
        }
        all.face = PKKey.Face(title: StemS.allTitle, height: 22)
        all.help = StemS.allHelp
        all.action = { [weak self] in guard let self else { return }; PerformStemsModel.shared.reset(self.d) }
        rail.set(pads)
        button.face = PKKey.Face(height: 22)
        progress.style = .bar
        progress.isIndeterminate = false
        progress.controlSize = .small
        progress.minValue = 0; progress.maxValue = 1
        for v in [title, rail, all, info, text, hint, button, progress] as [NSView] { addSubview(v) }
        uiAnchor("perf.stems.\(d)")
    }
    required init?(coder: NSCoder) { fatalError() }

    private static func padMenu(_ d: Int, _ k: StemKind) -> NSMenu {
        let m = NSMenu()
        m.addItem(PKMenuItem(StemS.solo(k)) { PerformStemsModel.shared.solo(d, k) })
        m.addItem(PKMenuItem(StemS.allTitle) { PerformStemsModel.shared.reset(d) })
        return m
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, obs == nil {
            PerformStemsModel.shared.start()
            obs = PKObservation { [weak self] in self?.refresh() }
        }
    }

    func refresh() {
        let stems = PerformStemsModel.shared
        let st = stems.deck[d], tr = stems.track[d]
        let reason = PerformStemsModel.demo ? nil : emptyReason
        if st.ready {
            mode = 0
            for (i, p) in pads.enumerated() {
                var f = p.face; f.lit = st.on[i]; p.face = f
                p.reason = reason
            }
            show(all, st.active)
        } else if let why = reason {
            mode = 1
            text.set(why, color: PKColor.faint)
        } else {
            switch tr.state {
            case "running":
                mode = 2
                progress.doubleValue = tr.progress
                text.set(StemS.separating(Int(tr.progress * 100), stage: tr.stage), color: PKColor.muted, font: PKFont.mono(10))
            case "queued":
                mode = 3
                text.set(StemS.queued(stems.ahead(d)), color: PKColor.muted, font: PKFont.body(10.5))
                setButton(StemS.now, icon: nil, help: StemS.nowHelp) { [d] in PerformStemsModel.shared.prepareDeck(d) }
            case "ready":
                mode = 1
                text.set(stems.attachState(d)?.state == "error" ? StemS.attachFailed(stems.attachState(d)?.error ?? "") : StemS.attaching,
                         color: PKColor.muted, font: PKFont.body(10.5))
            case "error":
                mode = 3
                text.set(StemS.failed(tr.error ?? ""), color: PKColor.danger, font: PKFont.body(10.5))
                text.toolTip = tr.error
                setButton(StemS.retry, icon: nil, help: StemS.prepareHelp) { [d] in PerformStemsModel.shared.prepareDeck(d) }
            default:
                mode = 4
                setButton(StemS.prepare, icon: "waveform.path", help: StemS.prepareHelp) { [d] in PerformStemsModel.shared.prepareDeck(d) }
            }
        }
        needsLayout = true
    }

    private func setButton(_ t: String, icon: String?, help: String, _ run: @escaping () -> Void) {
        var f = button.face; f.title = t; f.icon = icon; button.face = f
        button.help = help
        button.action = run
    }

    override func layout() {
        super.layout()
        let h = bounds.height
        let t = title.ideal
        title.place(in: CGRect(x: 0, y: ((h - t.height) / 2).rounded(), width: t.width, height: t.height))
        var x: CGFloat = 38 + 4
        func mid(_ hh: CGFloat) -> CGFloat { ((h - hh) / 2).rounded() }
        show(rail, mode == 0)
        show(all, mode == 0 && PerformStemsModel.shared.deck[d].active)
        show(text, mode == 1 || mode == 2 || mode == 3)
        show(progress, mode == 2)
        show(button, mode == 3 || mode == 4)
        show(hint, mode == 4)
        let infoW = info.ideal.width
        let right = bounds.width - infoW
        place(info, CGRect(x: right, y: mid(info.ideal.height), width: infoW, height: info.ideal.height))
        switch mode {
        case 0:
            place(rail, CGRect(x: x, y: mid(22), width: rail.idealWidth, height: 22))
            x += rail.idealWidth + 4
            if !all.isHidden { place(all, CGRect(x: x, y: mid(22), width: all.idealWidth, height: 22)) }
        case 1:
            let s = text.ideal
            text.place(in: CGRect(x: x, y: mid(s.height), width: min(s.width, max(right - 4 - x, 0)), height: s.height))
        case 2:
            place(progress, CGRect(x: x, y: mid(12), width: 90, height: 12))
            x += 94
            let s = text.ideal
            text.place(in: CGRect(x: x, y: mid(s.height), width: min(s.width, max(right - 4 - x, 0)), height: s.height))
        case 3:
            let s = text.ideal
            let bw = button.idealWidth
            let tw = min(s.width, max(right - 4 - x - 4 - bw, 0))
            text.place(in: CGRect(x: x, y: mid(s.height), width: tw, height: s.height))
            x += tw + 4
            place(button, CGRect(x: x, y: mid(22), width: bw, height: 22))
        default:
            let bw = button.idealWidth
            place(button, CGRect(x: x, y: mid(22), width: bw, height: 22))
            x += bw + 4
            // never cut mid-word: the long hint, the short one, or none (the button's tooltip says it)
            let room = right - x
            var s = StemS.prepareHint
            if PKFont.width(s, PKFont.body(10.5)) > room { s = StemS.prepareHintShort }
            if PKFont.width(s, PKFont.body(10.5)) > room { s = "" }
            hint.set(s)
            show(hint, !s.isEmpty)
            if !s.isEmpty {
                let hs = hint.ideal
                hint.place(in: CGRect(x: x, y: mid(hs.height), width: hs.width, height: hs.height))
                if UIAnchors.enabled { hint.uiAnchor("perfrow.stemsHint.\(d)") }
            }
        }
    }

    private func toggleInfo() {
        if let p = popover, p.isShown { p.close(); return }
        popover = PKPopover.show(PerformStemsInfo(d: d), state: state, from: info, below: true, width: 360)
    }
}
